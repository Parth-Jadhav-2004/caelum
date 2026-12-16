//! Hash-check publisher artifacts, then use just their native binaries. Wheels
//! are ZIP containers. Python, its package manager and bindings are not used.
use super::*;
use serde::Deserialize;
use std::{collections::BTreeMap, io::Read, time::Duration};

#[derive(Deserialize)]
struct Archive {
    url: String,
    sha256: String,
    bytes: u64,
}

fn fetch(cache: &Path, source: &Archive) -> Result<PathBuf> {
    let name = source.url.rsplit('/').next().context("Missing filename.")?;
    let path = cache.join(name);
    ensure!(!path.is_symlink(), "Refusing a redirected archive path.");
    if path.exists() {
        ensure!(
            path.metadata()?.len() == source.bytes
                && caelum_native::models::sha256(&path)? == source.sha256,
            "Invalid cached archive. Remove {} and retry.",
            path.display()
        );
        return Ok(path);
    }
    println!("Downloading {name}");
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(300))
        .build()?;
    let mut temp = tempfile::NamedTempFile::new_in(cache)?;
    let mut response = client
        .get(&source.url)
        .send()?
        .error_for_status()?
        .take(source.bytes + 1);
    let size = io::copy(&mut response, &mut temp)?;
    temp.as_file().sync_all()?;
    ensure!(
        size == source.bytes && caelum_native::models::sha256(temp.path())? == source.sha256,
        "Wrong hash or length for {name}."
    );
    temp.persist_noclobber(&path)?;
    Ok(path)
}

pub(crate) struct Runtime {
    pub lib: PathBuf,
    pub licenses: PathBuf,
    bin: PathBuf,
    root: PathBuf,
    ship: Vec<PathBuf>,
}
impl Runtime {
    fn library(&mut self, file: &Path, ship: bool) -> Result<PathBuf> {
        let name = file.file_name().context("Missing native filename.")?;
        let target = self.lib.join(name);
        fs::copy(file, &target)?;
        if ship {
            self.ship.push(target.clone());
        }
        Ok(target)
    }
    fn binary(&mut self, file: &Path) -> Result<()> {
        let target = self
            .bin
            .join(file.file_name().context("Missing runtime filename.")?);
        fs::copy(file, &target)?;
        self.ship.push(target);
        Ok(())
    }
    fn extract(&mut self, pkg: &str, src: &Path, tmp: &Path) -> Result<()> {
        let dest = tmp.join(pkg);
        fs::create_dir(&dest)?;
        if src.to_string_lossy().contains(".tar.") {
            run(Command::new("tar").arg("-xf").arg(src).arg("-C").arg(&dest))?;
        } else {
            let mut zip = zip::ZipArchive::new(io::BufReader::new(File::open(src)?))?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                if !entry.is_file() || entry.is_symlink() {
                    continue;
                }
                let path = dest.join(
                    entry
                        .enclosed_name()
                        .context("Unsafe runtime archive path.")?,
                );
                fs::create_dir_all(path.parent().unwrap())?;
                io::copy(&mut entry, &mut File::create(path)?)?;
            }
        }
        let mut count = 0;
        for file in files(&dest)? {
            let relative = file.strip_prefix(&dest)?;
            let name = file.file_name().unwrap().to_string_lossy();
            let parent = file
                .parent()
                .and_then(|p| p.file_name())
                .unwrap_or_default()
                .to_string_lossy();
            if name.starts_with("LICENSE") || name.starts_with("COPYING") {
                let path = self.licenses.join(pkg).join(relative);
                fs::create_dir_all(path.parent().unwrap())?;
                fs::copy(&file, path)?;
                continue;
            }
            match pkg {
                "redist"
                    if parent == "Microsoft.VC143.CRT"
                        && matches!(
                            &*name,
                            "msvcp140.dll"
                                | "vcruntime140.dll"
                                | "vcruntime140_1.dll"
                                | "msvcp140_atomic_wait.dll"
                        ) =>
                {
                    self.binary(&file)?;
                }
                "cuda" if matches!(&*name, "cudart_static.lib" | "libcudart_static.a") => {
                    self.library(&file, false)?;
                }
                "openblas"
                    if parent == "numpy.libs"
                        && caelum_native::blas::LIBRARIES
                            .iter()
                            .any(|&(file, _)| file == name) =>
                {
                    if cfg!(windows) {
                        self.binary(&file)?;
                    } else {
                        self.library(&file, true)?;
                    }
                }
                "ctranslate2"
                    if parent == "ctranslate2"
                        && matches!(&*name, "libiomp5md.dll" | "ctranslate2.dll") =>
                {
                    self.binary(&file)?
                }
                "ctranslate2" if parent == "ctranslate2.libs" && name.contains(".so") => {
                    let path = self.library(&file, true)?;
                    #[cfg(unix)]
                    if name.starts_with("libctranslate2-") {
                        link(&path, &self.lib.join("libctranslate2.so"))?;
                    }
                    #[cfg(windows)]
                    let _ = path;
                }
                "transcribe" if parent == "_native" && name.ends_with(".dll") => {
                    self.binary(&file)?
                }
                "transcribe" if parent == "_native" && name.ends_with(".so") => {
                    self.library(&file, true)?;
                }
                "sherpa"
                    if parent == "lib"
                        && matches!(&*name, "sherpa-onnx-c-api.lib" | "onnxruntime.lib") =>
                {
                    self.library(&file, false)?;
                }
                "sherpa"
                    if parent == "lib"
                        && matches!(
                            &*name,
                            "onnxruntime.dll"
                                | "onnxruntime_providers_shared.dll"
                                | "sherpa-onnx-c-api.dll"
                                | "libonnxruntime.so"
                                | "libsherpa-onnx-c-api.so"
                        ) =>
                {
                    self.library(&file, true)?;
                }
                _ => continue,
            }
            count += 1;
        }
        ensure!(count > 0, "Missing native libraries for {pkg}.");
        if pkg == "openblas" {
            ensure!(
                count == caelum_native::blas::LIBRARIES.len(),
                "Incomplete OpenBLAS archive."
            );
            caelum_native::blas::verified_path(self.math_dir())?;
        }
        Ok(())
    }

    fn math_dir(&self) -> &Path {
        if cfg!(windows) { &self.bin } else { &self.lib }
    }

    pub fn environment<'a>(&self, cmd: &'a mut Command) -> &'a mut Command {
        cmd.env("CAELUM_TEST_RUNTIME", self.math_dir())
            .env("TRANSCRIBE_DIR", &self.root)
            .env("SHERPA_ONNX_LIB_DIR", &self.lib)
            .env("CMAKE_LIBRARY_PATH", &self.lib);
        let prepend = |var: &str, paths: &[&Path]| {
            let current = env::var_os(var).unwrap_or_default();
            env::join_paths(
                paths
                    .iter()
                    .map(|p| p.to_path_buf())
                    .chain(env::split_paths(&current).filter(|p| !p.as_os_str().is_empty())),
            )
            .unwrap()
        };
        if cfg!(windows) {
            cmd.env("LIB", prepend("LIB", &[&self.lib]))
                .env("PATH", prepend("PATH", &[&self.bin, &self.lib]));
        } else {
            cmd.env("LIBRARY_PATH", prepend("LIBRARY_PATH", &[&self.lib]))
                .env("LD_LIBRARY_PATH", prepend("LD_LIBRARY_PATH", &[&self.lib]));
        }
        cmd
    }

    pub fn stage(&self, dest: &Path) -> Result<()> {
        for file in &self.ship {
            let dst = dest.join(file.file_name().unwrap());
            ensure!(!dst.exists(), "Two libraries have the same name.");
            fs::copy(file, dst)?;
        }
        #[cfg(unix)]
        link_sonames(dest)?;
        Ok(())
    }
}

#[cfg(unix)]
fn link(src: &Path, dest: &Path) -> Result<()> {
    let name = src.file_name().context("Missing library name.")?;
    if dest.is_symlink() {
        ensure!(
            fs::read_link(dest)? == Path::new(name),
            "Stale library link. Clean the native packaging directory."
        );
    } else {
        std::os::unix::fs::symlink(name, dest)?;
    }
    Ok(())
}
#[cfg(unix)]
fn link_sonames(dir: &Path) -> Result<()> {
    for file in files(dir)? {
        if !file.file_name().unwrap().to_string_lossy().contains(".so") {
            continue;
        }
        let name = output_text(Command::new("patchelf").arg("--print-soname").arg(&file))?;
        let name = name.trim();
        if !name.is_empty() && file.file_name().unwrap() != name {
            ensure!(
                Path::new(name).file_name() == Some(std::ffi::OsStr::new(name)),
                "Invalid shared library name."
            );
            link(&file, &dir.join(name))?;
        }
    }
    Ok(())
}

fn cache_dir(work: &Path) -> Result<PathBuf> {
    let cache = env::var_os("CAELUM_PACKAGE_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| work.join("cache"));
    fs::create_dir_all(&cache)?;
    Ok(cache)
}

/// Use the same verified builder and Type 2 runtime as the existing AppImage.
/// Neither tool is part of the portable payload or the installed packages.
pub fn appimage_tools(work: &Path, temp: &Path) -> Result<()> {
    let cache = cache_dir(work)?;
    let manifest: BTreeMap<String, Archive> =
        serde_json::from_str(include_str!("../assets/runtimes.json"))?;
    for (id, name) in [
        ("appimage-tool", "appimagetool"),
        ("appimage-runtime", "runtime-x86_64"),
    ] {
        let source = manifest.get(id).context("Missing AppImage dependency.")?;
        let path = fetch(&cache, source)?;
        fs::copy(path, temp.join(name))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.join("appimagetool"), fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

pub fn prepare(work: &Path, ct2: &Path) -> Result<Runtime> {
    let cache = cache_dir(work)?;
    let manifest: BTreeMap<String, Archive> =
        serde_json::from_str(include_str!("../assets/runtimes.json"))?;
    let platform = std::env::consts::OS;
    let root = work.join(platform);
    let mut rt = Runtime {
        lib: root.join("lib"),
        bin: root.join("bin"),
        licenses: root.join("notices"),
        root,
        ship: vec![],
    };
    for path in [&rt.lib, &rt.bin, &rt.licenses] {
        fs::create_dir_all(path)?;
    }
    let tmp = tempfile::tempdir_in(work)?;
    for (name, source) in manifest {
        let (os, pkg) = name.split_once('-').context("Invalid build manifest.")?;
        if os != platform {
            continue;
        }
        println!("Checking {name}…");
        let path = fetch(&cache, &source)?;
        rt.extract(pkg, &path, tmp.path())?;
    }
    if cfg!(windows) {
        import(&rt, "ctranslate2", false)?;
        import(&rt, "transcribe", true)?;
    }
    #[cfg(unix)]
    link_sonames(&rt.lib)?;
    let manifest = serde_json::json!({"shared":true,"lib_dir":"lib","libraries":["transcribe"],"module_dir":if cfg!(windows){"bin"}else{"lib"}});
    // transcribe-cpp-sys watches this file. Keep its timestamp when packaging
    // the same runtime again so Cargo can reuse the linked desktop binary.
    let path = rt.lib.join("transcribe-link.json");
    let bytes = serde_json::to_vec(&manifest)?;
    if fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
        fs::write(path, bytes)?;
    }
    let build = tmp.path().join("cpu-features");
    run(Command::new("cmake")
        .arg("-S")
        .arg(ct2.join("third_party/cpu_features"))
        .arg("-B")
        .arg(&build)
        .args([
            "-G",
            "Ninja",
            "-DCMAKE_BUILD_TYPE=Release",
            "-DBUILD_TESTING=OFF",
            "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
        ]))?;
    run(Command::new("cmake")
        .arg("--build")
        .arg(&build)
        .args(["--target", "cpu_features"]))?;
    let cpu = files(&build)?
        .into_iter()
        .find(|file| file.ends_with("cpu_features.lib") || file.ends_with("libcpu_features.a"))
        .context("Missing CPU features library.")?;
    rt.library(&cpu, false)?;
    for (id, path) in [
        ("ctranslate2", ct2.join("LICENSE")),
        ("cpu-features", ct2.join("third_party/cpu_features/LICENSE")),
    ] {
        fs::copy(path, rt.licenses.join(format!("{id}.txt")))?;
    }
    Ok(rt)
}

// Native publisher DLLs contain the C/C++ ABI used by the corresponding
// pinned crates. Generate the MSVC import libraries from those exact exports.
fn import(runtime: &Runtime, name: &str, c_only: bool) -> Result<()> {
    let dll = format!("{name}.dll");
    let symbols = output_text(
        Command::new("dumpbin.exe")
            .args(["/nologo", "/exports"])
            .arg(runtime.bin.join(&dll)),
    )?;
    let mut definitions = String::new();
    for line in symbols.lines() {
        let mut fields = line.split_whitespace();
        let Some(ordinal) = fields.next() else {
            continue;
        };
        if ordinal.parse::<u32>().is_err() {
            continue;
        }
        let (Some(hint), Some(address), Some(symbol)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if u32::from_str_radix(hint, 16).is_err() || u64::from_str_radix(address, 16).is_err() {
            continue;
        }
        if c_only && !symbol.starts_with("transcribe_") {
            continue;
        }
        definitions.push_str(symbol);
        definitions.push('\n');
    }
    ensure!(!definitions.is_empty(), "No exports in {dll}.");
    let def = runtime.lib.join(format!("{name}.def"));
    fs::write(&def, format!("LIBRARY {dll}\nEXPORTS\n{definitions}"))?;
    let lib = runtime.lib.join(format!("{name}.lib"));
    run(Command::new("lib.exe")
        .args(["/nologo", "/machine:x64"])
        .arg(format!("/def:{}", def.display()))
        .arg(format!("/out:{}", lib.display())))?;
    Ok(())
}
