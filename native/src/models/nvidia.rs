//! Optional, user-requested NVIDIA installation. Extract only native libraries
//! from pinned archives. Never invoke a package installer or edit system PATH.
use super::*;
use std::collections::BTreeMap;

const CATALOG_JSON: &str = include_str!("../../assets/nvidia.json");
type Files = BTreeMap<String, (u64, String)>;
// Derived from the hash-pinned archives. A writable profile receipt must
// never be the authority for executable library names or content.
static LIBRARIES: LazyLock<BTreeMap<String, Files>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/nvidia-files.json"))
        .expect("Pinned NVIDIA library manifest")
});
const VERSION: &str = "native-cu12-1";
const MAX_EXTRACTED: u64 = 7_800_000_000;

#[derive(Deserialize)]
struct Package {
    name: String,
    url: String,
    bytes: u64,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
struct Receipt {
    version: String,
    packages: Vec<String>,
    files: Files,
}

fn packages() -> Result<Vec<Package>> {
    let mut all: BTreeMap<String, Vec<Package>> = serde_json::from_str(CATALOG_JSON)?;
    ensure!(
        cfg!(target_arch = "x86_64"),
        "The optional NVIDIA runtime requires x64 Linux or Windows."
    );
    all.remove(std::env::consts::OS)
        .context("This platform has no NVIDIA package.")
}

fn components(p: &Profile) -> PathBuf {
    p.data.join("components")
}

pub(crate) fn directory(p: &Profile) -> PathBuf {
    components(p).join(VERSION)
}

fn receipt(root: &Path) -> Result<Receipt> {
    let file = root.join("receipt.json");
    ensure!(
        !root.is_symlink() && regular(&file),
        "Not a Caelum runtime."
    );
    let data: Receipt = read_receipt(&file, 128 * 1024)?;
    ensure!(
        data.version == VERSION
            && data
                .packages
                .iter()
                .eq(packages()?.iter().map(|p| &p.sha256)),
        "Unknown runtime version."
    );
    Ok(data)
}

fn check_files(root: &Path, full: bool) -> Result<()> {
    let data = receipt(root)?;
    ensure!(
        LIBRARIES.get(std::env::consts::OS) == Some(&data.files),
        "Unexpected NVIDIA library manifest."
    );
    let required: &[&str] = if cfg!(windows) {
        &[
            "sherpa-onnx-c-api.dll",
            "onnxruntime.dll",
            "onnxruntime_providers_cuda.dll",
            "cublas64_12.dll",
            "cudart64_12.dll",
            "cudnn64_9.dll",
        ]
    } else {
        &[
            "libsherpa-onnx-c-api.so",
            "libonnxruntime.so",
            "libonnxruntime_providers_cuda.so",
            "libcublas.so.12",
            "libcudart.so.12",
            "libcudnn.so.9",
        ]
    };
    ensure!(
        required.iter().all(|name| data.files.contains_key(*name)),
        "Missing NVIDIA libraries."
    );
    let lib = root.join("lib");
    ensure!(
        !lib.is_symlink() && fs::read_dir(&lib)?.count() == data.files.len(),
        "Unexpected runtime library."
    );
    for (name, (bytes, digest)) in data.files {
        ensure!(
            safe_name(&name) && bytes > 0 && matches(&lib.join(&name), bytes, &digest, full),
            "Damaged NVIDIA library: {name}"
        );
    }
    Ok(())
}

// Run before adding the directory to the worker's loader path. Restrict
// this cost to a cold CUDA load, never to app startup or an idle UI update.
pub(crate) fn verify_for_execution(p: &Profile) -> Result<()> {
    check_files(&directory(p), true)
}

pub fn installed(p: &Profile) -> bool {
    check_files(&directory(p), false).is_ok()
}

pub fn install(p: &Profile) -> Result<()> {
    let packages = packages()?;
    let dest = directory(p);
    let parent = components(p);
    private_dir(&parent)?;
    let cache = parent.join(".cu12-download");
    private_dir(&cache)?;
    let lock_path = cache.join(".lock");
    ensure!(!lock_path.is_symlink(), "Invalid runtime lock.");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    fs2::FileExt::try_lock_exclusive(&lock).context("Another NVIDIA installation is active.")?;
    let previous = parent.join(format!(".{VERSION}-previous"));
    if previous.try_exists()? {
        receipt(&previous)?;
        if dest.try_exists()? {
            check_files(&dest, true)?;
            fs::remove_dir_all(&previous)?;
        } else {
            fs::rename(&previous, &dest)?;
        }
    }
    if dest.try_exists()? {
        receipt(&dest).context("Another folder occupies the NVIDIA runtime location.")?;
        if check_files(&dest, true).is_ok() {
            return Ok(());
        }
    }
    let stage = tempfile::Builder::new()
        .prefix(".native-cu12-")
        .tempdir_in(&parent)?;
    let total = packages.iter().map(|p| p.bytes).sum();
    ensure!(
        fs2::available_space(&cache)? > MAX_EXTRACTED + total,
        "Free 11 GB of disk space to install the optional NVIDIA runtime."
    );
    let stop = AtomicBool::new(false);
    let runtime = download_runtime()?;
    let client = Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(3600))
        .connect_timeout(Duration::from_secs(20))
        .build()?;
    let mut percent = 0;
    let mut status = |event: Download| {
        let next = event.received * 100 / event.total.max(1);
        if next > percent {
            eprintln!("Downloading NVIDIA libraries… {next}%");
            percent = next;
        }
    };
    let mut transfer = Transfer {
        runtime: &runtime,
        client: &client,
        stop: &stop,
        report: &mut status,
        total,
        done: 0,
        last: Instant::now(),
    };
    let mut unpacker = Unpacker::new(stage.path())?;
    let mut parts = Vec::new();
    for pkg in packages {
        let part = cache.join(format!("{}.part", pkg.sha256));
        transfer
            .fetch(&pkg.url, &part, pkg.bytes, &pkg.sha256)
            .with_context(|| format!("Could not download {}.", pkg.name))?;
        eprintln!("Verifying and unpacking {}…", pkg.name);
        if pkg.name == "sherpa-onnx" {
            unpacker.sherpa(&part)?;
        } else {
            unpacker.nvidia(&part, &pkg.name)?;
        }
        unpacker.receipt.packages.push(pkg.sha256);
        parts.push(part);
    }
    crate::profile::write_private(
        &stage.path().join("receipt.json"),
        &serde_json::to_vec(&unpacker.receipt)?,
    )?;
    check_files(stage.path(), false)?;
    if dest.try_exists()? {
        fs::rename(&dest, &previous)
            .context("Close Caelum before repairing the NVIDIA runtime.")?;
    }
    if let Err(e) = fs::rename(stage.path(), &dest) {
        if previous.exists() {
            fs::rename(&previous, &dest)?;
        }
        return Err(e.into());
    }
    if previous.exists() {
        fs::remove_dir_all(previous)?;
    }
    for part in parts {
        fs::remove_file(part)?;
    }
    Ok(())
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

struct Unpacker<'a> {
    root: &'a Path,
    receipt: Receipt,
    remaining: u64,
}
impl<'a> Unpacker<'a> {
    fn new(root: &'a Path) -> Result<Self> {
        private_dir(&root.join("lib"))?;
        private_dir(&root.join("licenses"))?;
        Ok(Self {
            root,
            remaining: MAX_EXTRACTED,
            receipt: Receipt {
                version: VERSION.into(),
                files: BTreeMap::new(),
                packages: vec![],
            },
        })
    }
    fn store(&mut self, name: &str, mut reader: impl Read, bytes: u64) -> Result<()> {
        ensure!(
            safe_name(name) && bytes > 0 && bytes <= self.remaining,
            "Invalid runtime entry."
        );
        let path = self.root.join("lib").join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        ensure!(
            std::io::copy(&mut reader.by_ref().take(bytes + 1), &mut file)? == bytes,
            "Damaged runtime archive."
        );
        file.sync_all()?;
        drop(file);
        self.remaining -= bytes;
        self.receipt
            .files
            .insert(name.into(), (bytes, sha256(&path)?));
        Ok(())
    }
    fn license(&self, pkg: &str, mut reader: impl Read) -> Result<()> {
        let mut out = File::create(self.root.join("licenses").join(format!("{pkg}.txt")))?;
        ensure!(
            std::io::copy(&mut reader.by_ref().take(4_000_001), &mut out)? <= 4_000_000,
            "Invalid license file."
        );
        Ok(())
    }
    fn nvidia(&mut self, archive: &Path, pkg: &str) -> Result<()> {
        let mut zip = zip::ZipArchive::new(BufReader::new(File::open(archive)?))?;
        for index in 0..zip.len() {
            let entry = zip.by_index(index)?;
            if !entry.is_file() || entry.is_symlink() {
                continue;
            }
            let path = entry
                .enclosed_name()
                .context("Invalid runtime archive path.")?;
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Invalid library name.")?;
            let parent = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str());
            if name.starts_with("License") || name.starts_with("LICENSE") {
                self.license(pkg, entry)?;
            } else if path.starts_with("nvidia")
                && (if cfg!(windows) {
                    parent == Some("bin") && name.ends_with(".dll")
                } else {
                    parent == Some("lib") && name.contains(".so")
                })
            {
                let bytes = entry.size();
                self.store(name, entry, bytes)?;
            }
        }
        Ok(())
    }
    fn sherpa(&mut self, archive: &Path) -> Result<()> {
        let source = bzip2::read::BzDecoder::new(BufReader::new(File::open(archive)?));
        let mut tar = tar::Archive::new(source);
        for file in tar.entries()? {
            let entry = file?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let path = entry.path()?.into_owned();
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Invalid speech runtime library name.")?;
            if name.starts_with("LICENSE") {
                self.license("sherpa-onnx", entry)?;
                continue;
            }
            // Windows releases duplicate ONNX DLLs under bin and lib.
            if path.parent().and_then(|p| p.file_name()) != Some(std::ffi::OsStr::new("lib")) {
                continue;
            }
            let lib = name.trim_start_matches("lib");
            if !(lib.starts_with("onnxruntime.")
                || lib.starts_with("onnxruntime_providers_shared.")
                || lib.starts_with("onnxruntime_providers_cuda.")
                || lib.starts_with("sherpa-onnx-c-api."))
            {
                continue;
            }
            if cfg!(windows) && !lib.ends_with(".dll") || !cfg!(windows) && !lib.contains(".so") {
                continue;
            }
            let bytes = entry.size();
            self.store(name, entry, bytes)?;
        }
        // Both pinned archives ship regular files under their runtime names.
        // The Linux ONNX Runtime SONAME is libonnxruntime.so (no .1 alias).
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_pins_both_native_targets() {
        let packages: BTreeMap<String, Vec<Package>> = serde_json::from_str(CATALOG_JSON).unwrap();
        for os in ["linux", "windows"] {
            let entries = &packages[os];
            let libs = &LIBRARIES[os];
            assert!(
                libs.len() > 20
                    && libs.values().map(|(bytes, _)| bytes).sum::<u64>() < MAX_EXTRACTED
            );
            for (name, (bytes, digest)) in libs {
                assert!(safe_name(name) && *bytes > 0);
                assert_eq!(digest.len(), 64);
            }
            assert_eq!(entries.len(), 8);
            for pkg in entries {
                assert!(pkg.url.starts_with("https://") && pkg.bytes > 0);
                assert!(safe_name(&pkg.name));
                assert_eq!(pkg.sha256.len(), 64);
            }
        }
    }
    #[test]
    fn a_profile_cannot_authorize_a_replacement_library() {
        let dir = tempfile::tempdir().unwrap();
        let mut receipt = Receipt {
            version: VERSION.into(),
            files: LIBRARIES[std::env::consts::OS].clone(),
            packages: packages().unwrap().into_iter().map(|p| p.sha256).collect(),
        };
        receipt.files.first_entry().unwrap().get_mut().1 = "0".repeat(64);
        fs::write(
            dir.path().join("receipt.json"),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        let e = check_files(dir.path(), false).unwrap_err();
        assert!(e.to_string().contains("manifest"));
    }
    #[test]
    fn invalid_archive_entries_cannot_escape_or_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let mut u = Unpacker::new(dir.path()).unwrap();
        for invalid in ["", "../oops", "C:\\oops", "..", "/tmp/file"] {
            assert!(u.store(invalid, &b"ok"[..], 2).is_err());
        }
        u.store("a.dll", &b"ok"[..], 2).unwrap();
        assert!(u.store("a.dll", &b"no"[..], 2).is_err());
        assert!(!dir.path().join("oops").exists());
    }
}
