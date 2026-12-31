//! The committed catalog is the only source of paths, URLs, lengths and hashes.
mod inspect;
#[cfg(feature = "local")]
pub mod nvidia;
use crate::profile::{Profile, private_dir};
use anyhow::{Context, Result, bail, ensure};
use chrono::Utc;
use reqwest::{Client, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

#[derive(Deserialize)]
struct Catalog {
    version: u32,
    models: Vec<Model>,
}
#[derive(Deserialize)]
pub struct Model {
    pub id: String,
    pub label: String,
    pub blurb: String,
    pub runtime: String,
    pub languages: Vec<String>,
    pub auto_language: bool,
    pub tier: String,
    pub licence: Licence,
    pub revision: String,
    pub files: Vec<Weight>,
    pub sources: Vec<Source>,
    pub download_bytes: u64,
    pub disk_bytes: u64,
    pub min_disk_free_mb: u64,
    #[serde(default)]
    pub min_mem_total_mb: u64,
    pub min_ram_available_mb: u64,
}
#[derive(Deserialize)]
pub struct Licence {
    pub id: String,
    pub attribution: String,
    pub url: String,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Weight {
    pub role: String,
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    Files {
        base: String,
    },
    Archive {
        url: String,
        bytes: u64,
        sha256: String,
        strip: usize,
    },
}
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/model_catalog.json"))
        .expect("Checked-in model catalog")
});
pub fn catalog() -> &'static [Model] {
    &CATALOG.models
}
/// The previous desktop app records a setup choice separately from the
/// active configuration. Restoring it must never initiate a network request.
#[cfg(any(feature = "desktop", test))]
pub fn pending_selection(profile: &Profile) -> Result<Option<String>> {
    let path = profile.data.join("models/pending-use.json");
    let Some(bytes) = crate::profile::read_private(&path, true)? else {
        return Ok(None);
    };
    Ok(serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|value| value["id"].as_str().and_then(find))
        .filter(|model| !model.retired())
        .map(|model| model.id.clone()))
}

#[cfg(any(feature = "desktop", test))]
pub fn save_pending_selection(profile: &Profile, id: Option<&str>) -> Result<()> {
    let path = profile.data.join("models/pending-use.json");
    if let Some(id) = id {
        ensure!(
            find(id).is_some_and(|m| !m.retired()),
            "Unknown speech model."
        );
        crate::profile::write_private(&path, &serde_json::to_vec(&json!({"id": id}))?)?;
    } else if crate::profile::open_private(&path, true)?.is_some() {
        fs::remove_file(&path)?;
    }
    Ok(())
}

pub fn find(id: &str) -> Option<&'static Model> {
    catalog().iter().find(|m| m.id == id)
}
pub fn storage_bytes(profile: &Profile) -> u64 {
    fn size(path: &Path, depth: u8) -> u64 {
        if depth > 12 || path.is_symlink() {
            return 0;
        }
        let Ok(entries) = fs::read_dir(path) else {
            return 0;
        };
        entries
            .flatten()
            .filter_map(|e| {
                let ty = e.file_type().ok()?;
                if ty.is_file() {
                    Some(e.metadata().ok()?.len())
                } else if ty.is_dir() {
                    Some(size(&e.path(), depth + 1))
                } else {
                    None
                }
            })
            .fold(0u64, u64::saturating_add)
    }
    size(&profile.data.join("models"), 0)
}
pub fn logical_cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

#[cfg(windows)]
pub(crate) fn peak_rss_mb() -> Option<f64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    // The kernel fills only the supplied structure for this process.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    (ok != 0).then_some(counters.PeakWorkingSetSize as f64 / 1048576.)
}
#[cfg(unix)]
pub(crate) fn peak_rss_mb() -> Option<f64> {
    let stats = fs::read_to_string("/proc/self/status").ok()?;
    stats
        .lines()
        .find(|s| s.starts_with("VmHWM:"))?
        .split_whitespace()
        .nth(1)?
        .parse::<f64>()
        .ok()
        .map(|kb| kb / 1024.)
}

pub fn memory_mb() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut stats = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as _,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut stats) } != 0 {
            return (stats.ullTotalPhys >> 20, stats.ullAvailPhys >> 20);
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(info) = fs::read_to_string("/proc/meminfo") {
        let mb = |key: &str| {
            info.lines()
                .find_map(|l| {
                    l.strip_prefix(key)?
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()
                })
                .unwrap_or(0)
                / 1024
        };
        return (mb("MemTotal:"), mb("MemAvailable:"));
    }
    (0, 0)
}

pub fn supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        true
    }
}
pub fn recommend(language: &str) -> Option<&'static str> {
    let language = language.split(['-', '_']).next().unwrap_or_default();
    if !supported()
        || matches!(
            language,
            "hi" | "mr"
                | "bn"
                | "ta"
                | "te"
                | "gu"
                | "kn"
                | "ml"
                | "pa"
                | "or"
                | "ur"
                | "as"
                | "ne"
                | "sa"
        )
    {
        return None;
    }
    let (total, available) = memory_mb();
    recommend_for_resources(language, total, available, logical_cores())
}

fn recommend_for_resources(
    language: &str,
    total: u64,
    available: u64,
    cores: usize,
) -> Option<&'static str> {
    let matches = |id| find(id).unwrap().languages.iter().any(|l| l == language);
    if !language.is_empty() && !matches("parakeet-v3") {
        return Some(if matches("cohere-transcribe") && total >= 8192 {
            "cohere-transcribe"
        } else {
            "whisper-large-v3"
        });
    }
    if available < 2048 {
        return None;
    }
    if (language.is_empty() || language == "en") && (total < 6144 || available < 2500 || cores < 4)
    {
        return Some("whisper-base");
    }
    Some("parakeet-v3")
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex_lower(&Sha256::digest(bytes))
}

pub fn sha256(path: &Path) -> Result<String> {
    let (_, digest) = inspect::measure(File::open(path)?, u64::MAX, std::io::sink())?;
    Ok(digest)
}
// Parse from a bounded buffer. A JSON reader on a bare File issues a
// separate operating-system read for each byte of every model receipt.
fn read_receipt<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Model receipt is too large.");
    Ok(serde_json::from_slice(&bytes)?)
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !meta.is_symlink())
}
fn matches(path: &Path, bytes: u64, expected: &str, full: bool) -> bool {
    regular(path)
        && fs::metadata(path).is_ok_and(|m| m.len() == bytes)
        && (!full || sha256(path).is_ok_and(|s| s == expected))
}
fn stats(dir: &Path, model: &Model) -> Result<Value> {
    let mut result = json!({});
    for w in &model.files {
        let md = dir.join(&w.path).symlink_metadata()?;
        ensure!(
            md.is_file() && md.len() == w.bytes,
            "Missing or incomplete model file."
        );
        let ns = md
            .modified()?
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos() as u64;
        result[&w.path] = json!({"size":md.len(),"mtime_ns":ns});
    }
    Ok(result)
}
impl Model {
    #[cfg(feature = "local")]
    pub(crate) fn supports_cuda_worker(&self) -> bool {
        self.runtime.starts_with("sherpa-") || self.runtime == "faster-whisper"
    }

    // Keep pinned manifests for existing profiles, verification and safe removal.
    pub fn retired(&self) -> bool {
        matches!(
            self.id.as_str(),
            "parakeet-110m" | "whisper-turbo" | "moonshine-base"
        )
    }
    pub fn path(&self, p: &Profile) -> PathBuf {
        p.data.join("models").join(&self.id)
    }
    pub fn file(&self, dir: &Path, role: &str) -> Result<PathBuf> {
        Ok(dir.join(
            &self
                .files
                .iter()
                .find(|f| f.role == role)
                .context("Missing model file role.")?
                .path,
        ))
    }
    pub fn installed(&self, p: &Profile, full: bool) -> bool {
        self.verify_dir(&self.path(p), full).is_ok()
    }
    // A revoked receipt still identifies the files we can recheck offline.
    // Only verify_dir can authorize using the model or removing its folder.
    #[cfg(any(feature = "desktop", test))]
    pub(crate) fn has_current_receipt(&self, p: &Profile) -> bool {
        self.current_receipt(&self.path(p)).is_ok()
    }
    fn receipt_matches(&self, data: &Value) -> bool {
        data["id"] == self.id
            && data["catalog_version"] == CATALOG.version
            && data["revision"] == self.revision
            && data["files"] == json!(self.files)
    }
    fn current_receipt(&self, dir: &Path) -> Result<Value> {
        let receipt = dir.join("receipt.json");
        ensure!(
            !dir.is_symlink() && regular(&receipt),
            "Download this model first."
        );
        let data: Value = read_receipt(&receipt, 1_048_576)?;
        ensure!(
            self.receipt_matches(&data),
            "Model version or file list changed."
        );
        Ok(data)
    }
    fn verify_dir(&self, dir: &Path, full: bool) -> Result<()> {
        let data = self.current_receipt(dir)?;
        let current = stats(dir, self)?;
        ensure!(
            data.get("file_stats").is_none_or(|s| s == &current),
            "Model file times changed."
        );
        if full {
            for w in &self.files {
                ensure!(
                    sha256(&dir.join(&w.path))? == w.sha256,
                    "Model file verification failed."
                );
            }
        }
        Ok(())
    }
    #[cfg(any(feature = "desktop", test))]
    pub fn partial(&self, p: &Profile) -> u64 {
        let dir = p.data.join("models/.download").join(&self.id);
        // Most models in a catalog refresh have no staging directory.
        if dir
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return 0;
        }
        self.partial_in(&dir)
    }
    fn partial_in(&self, dir: &Path) -> u64 {
        let length = |path: PathBuf| {
            path.symlink_metadata()
                .ok()
                .filter(|m| m.is_file())
                .map_or(0, |m| m.len())
        };
        let files = self
            .files
            .iter()
            .map(|w| {
                length(dir.join("install").join(&w.path))
                    .max(length(dir.join(format!("{}.part", w.path))))
            })
            .sum::<u64>();
        files.max(length(dir.join("archive.tar.bz2.part")))
    }
    fn lock_file(p: &Profile, name: &str) -> Result<File> {
        let root = p.data.join("models");
        private_dir(&root)?;
        let path = root.join(name);
        ensure!(!path.is_symlink(), "Invalid model lock file.");
        Ok(OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?)
    }
    // Keep locks outside both directories that installation can rename.
    fn model_lock_file(&self, p: &Profile) -> Result<File> {
        ensure!(find(&self.id).is_some(), "Unknown speech model.");
        Self::lock_file(p, &format!(".{}.lock", self.id))
    }
    #[cfg(any(feature = "desktop", feature = "local", test))]
    pub(crate) fn read_lock(&self, p: &Profile) -> Result<File> {
        let lock = self.model_lock_file(p)?;
        fs2::FileExt::try_lock_shared(&lock).context("This model is being updated.")?;
        Ok(lock)
    }
    fn lock(&self, p: &Profile) -> Result<File> {
        let lock = self.model_lock_file(p)?;
        fs2::FileExt::try_lock_exclusive(&lock).context("Another model operation is running.")?;
        Ok(lock)
    }
    fn download_locks(&self, p: &Profile) -> Result<(File, File)> {
        let slot = Self::lock_file(p, ".lock")?;
        fs2::FileExt::try_lock_exclusive(&slot).context("Another download is running.")?;
        Ok((slot, self.lock(p)?))
    }
    pub fn remove(&self, p: &Profile, active: &str) -> Result<()> {
        let _lock = self.lock(p)?;
        // A different process may have selected this model since confirmation.
        let speech = p.load()?.stt;
        ensure!(
            active != self.id
                && !(speech.local_model == self.id
                    && (speech.engine == "local" || speech.fallback == "local")),
            "Select another speech model before removing this one."
        );
        let path = self.path(p);
        if path.exists() {
            self.verify_dir(&path, false)
                .context("Cannot remove an unrecognized model folder.")?;
            for entry in fs::read_dir(&path)? {
                let name = entry?.file_name();
                ensure!(
                    name == "receipt.json"
                        || self.files.iter().any(|file| name == file.path.as_str()),
                    "The model folder contains unrelated files. Move them before deleting this model."
                );
            }
            fs::remove_dir_all(path)?;
        }
        Ok(())
    }
    pub fn cancel(&self, p: &Profile) -> Result<()> {
        let _lock = self.lock(p)?;
        let dir = p.data.join("models/.download");
        private_dir(&dir)?;
        let path = dir.join(&self.id);
        ensure!(!path.is_symlink(), "Invalid staging folder.");
        if path.exists() {
            self.restore(p, &path)?;
            fs::remove_dir_all(path)?;
        }
        Ok(())
    }
    fn restore(&self, p: &Profile, work: &Path) -> Result<()> {
        let previous = work.join("previous");
        if previous.exists() && !self.path(p).exists() {
            ensure!(!previous.is_symlink(), "Invalid model backup.");
            fs::rename(previous, self.path(p))?;
        }
        Ok(())
    }

    pub fn download(
        &self,
        p: &Profile,
        stop: &AtomicBool,
        mut on_progress: impl FnMut(Download),
    ) -> Result<()> {
        ensure!(
            !self.retired(),
            "This model has been retired. Choose another model."
        );
        ensure!(
            supported(),
            "This processor does not support local speech recognition."
        );
        ensure!(
            memory_mb().0 >= self.min_mem_total_mb,
            "This model needs more system memory."
        );
        let _locks = self.download_locks(p)?;
        let root = p.data.join("models/.download");
        private_dir(&root)?;
        let work = root.join(&self.id);
        private_dir(&work)?;
        self.restore(p, &work)?;
        if self.installed(p, true) {
            return Ok(());
        }
        let dest = self.path(p);
        ensure!(!dest.is_symlink(), "Invalid model folder.");
        if dest.exists() {
            let receipt = dest.join("receipt.json");
            ensure!(
                regular(&receipt),
                "An unrelated folder occupies the model destination."
            );
            let record: Value = read_receipt(&receipt, 1_048_576)?;
            ensure!(
                record["id"] == self.id,
                "An unrelated folder occupies the model destination."
            );
        }
        let stage = work.join("install");
        private_dir(&stage)?;
        let runtime = download_runtime()?;
        let client = Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(3600))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        let mut last = anyhow::anyhow!("This model has no download source.");
        for source in &self.sources {
            let total = match source {
                Source::Files { .. } => self.files.iter().map(|f| f.bytes).sum(),
                Source::Archive { bytes, .. } => *bytes,
            };
            let mut transfer = Transfer {
                runtime: &runtime,
                client: &client,
                stop,
                report: &mut on_progress,
                total,
                done: 0,
                last: Instant::now() - Duration::from_secs(1),
            };
            let needed = total.saturating_sub(self.partial_in(&work))
                + 200_000_000
                + if matches!(source, Source::Archive { .. }) {
                    self.disk_bytes
                } else {
                    0
                };
            ensure!(
                fs2::available_space(&work)? >= needed,
                "Free at least {:.1} GB to download this model.",
                needed as f64 / 1e9
            );
            let result = match source {
                Source::Files { base } => self.files.iter().try_for_each(|w| -> Result<()> {
                    transfer.check()?;
                    let path = stage.join(&w.path);
                    if matches(&path, w.bytes, &w.sha256, true) {
                        transfer.done += w.bytes;
                        return Ok(());
                    }
                    let part = work.join(format!("{}.part", w.path));
                    transfer.fetch(&format!("{base}{}", w.path), &part, w.bytes, &w.sha256)?;
                    fs::rename(part, path)?;
                    Ok(())
                }),
                Source::Archive {
                    url,
                    bytes,
                    sha256,
                    strip,
                } => {
                    let part = work.join("archive.tar.bz2.part");
                    transfer.fetch(url, &part, *bytes, sha256).and_then(|_| {
                        transfer.state("Unpacking", 0);
                        self.extract(&part, &stage, *strip, stop)
                    })
                }
            };
            transfer.check()?;
            if let Err(e) = result {
                last = e;
                continue;
            }
            transfer.state("Verifying", 0);
            for w in &self.files {
                transfer.check()?;
                ensure!(
                    matches(&stage.join(&w.path), w.bytes, &w.sha256, true),
                    "Downloaded files failed verification."
                );
            }
            let receipt = json!({"id":self.id,"catalog_version":CATALOG.version,"revision":self.revision,"files":self.files,
                "file_stats":stats(&stage,self)?,"verified_at":Utc::now().to_rfc3339(),"source":source});
            crate::profile::write_private(
                &stage.join("receipt.json"),
                &serde_json::to_vec(&receipt)?,
            )?;
            transfer.check()?;
            transfer.state("Installing", 0);
            let previous = work.join("previous");
            if dest.exists() {
                ensure!(
                    !previous.exists(),
                    "An earlier model backup needs recovery."
                );
                fs::rename(&dest, &previous)?;
            }
            if let Err(e) = fs::rename(&stage, &dest) {
                self.restore(p, &work)?;
                return Err(e.into());
            }
            let _ = fs::remove_dir_all(&work);
            return Ok(());
        }
        Err(last)
    }
    fn extract(&self, path: &Path, stage: &Path, strip: usize, stop: &AtomicBool) -> Result<()> {
        let stream = bzip2::read::BzDecoder::new(BufReader::new(File::open(path)?));
        let mut tar = tar::Archive::new(stream);
        let mut seen = HashSet::new();
        for e in tar.entries()? {
            let mut e = e?;
            ensure!(!stop.load(Ordering::Relaxed), "Download paused.");
            let name = e.path()?;
            ensure!(
                name.components()
                    .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
                "Invalid archive path."
            );
            if e.header().entry_type().is_dir() {
                continue;
            }
            ensure!(e.header().entry_type().is_file(), "Invalid archive entry.");
            let relative = name.components().skip(strip).collect::<PathBuf>();
            let Some(w) = self.files.iter().find(|w| Path::new(&w.path) == relative) else {
                continue;
            };
            ensure!(
                seen.insert(&w.path) && e.size() == w.bytes,
                "Invalid model archive length."
            );
            let mut tmp = tempfile::NamedTempFile::new_in(stage)?;
            ensure!(
                std::io::copy(&mut e, &mut tmp)? == w.bytes,
                "Incomplete model archive."
            );
            tmp.persist(stage.join(&w.path))?;
        }
        ensure!(
            seen.len() == self.files.len(),
            "The archive is missing files."
        );
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Download {
    pub status: &'static str,
    pub received: u64,
    pub total: u64,
}
fn download_runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

struct Transfer<'a> {
    runtime: &'a tokio::runtime::Runtime,
    client: &'a Client,
    stop: &'a AtomicBool,
    report: &'a mut dyn FnMut(Download),
    total: u64,
    done: u64,
    last: Instant,
}
impl Transfer<'_> {
    fn check(&self) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Relaxed), "Download paused.");
        Ok(())
    }
    fn state(&mut self, status: &'static str, offset: u64) {
        (self.report)(Download {
            status,
            received: self.done + offset,
            total: self.total,
        });
        self.last = Instant::now();
    }
    async fn request(&self, url: &str, offset: u64) -> Result<reqwest::Response> {
        let mut request = self
            .client
            .get(inspect::source_url(url)?)
            .header(header::ACCEPT_ENCODING, "identity");
        if offset > 0 {
            request = request.header(header::RANGE, format!("bytes={offset}-"));
        }
        request
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Download stopped. Check your connection."))
    }
    fn fetch(&mut self, url: &str, path: &Path, size: u64, expected: &str) -> Result<()> {
        // Poll the stop flag even while waiting for headers or a body chunk.
        // Dropping the future closes the response before the model lock is released.
        let runtime = self.runtime;
        let stop = self.stop;
        runtime.block_on(async {
            let mut download = std::pin::pin!(self.download_file(url, path, size, expected));
            loop {
                if let Ok(result) =
                    tokio::time::timeout(Duration::from_millis(200), &mut download).await
                {
                    return result;
                }
                ensure!(!stop.load(Ordering::Acquire), "Download paused.");
            }
        })
    }
    async fn download_file(
        &mut self,
        url: &str,
        path: &Path,
        size: u64,
        expected: &str,
    ) -> Result<()> {
        ensure!(
            !path.is_symlink() && (!path.exists() || regular(path)),
            "Invalid download file."
        );
        let mut offset = path.metadata().map_or(0, |m| m.len());
        if offset == size && matches(path, size, expected, true) {
            self.done += size;
            return Ok(());
        }
        if offset >= size {
            fs::remove_file(path)?;
            offset = 0;
        }
        self.check()?;
        let mut res = self.request(url, offset).await?;
        if offset > 0 && !matches!(res.status().as_u16(), 200 | 206) {
            // Some CDNs reject Range requests outright (the Hugging Face
            // Xet bridge answers 502). Restart this file without Range;
            // the SHA-256 check below still guards the result.
            self.check()?;
            offset = 0;
            res = self.request(url, 0).await?;
        }
        match res.status().as_u16() {
            200 => offset = 0,
            206 => ensure!(
                res.headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.starts_with(&format!("bytes {offset}-"))),
                "Could not resume this file."
            ),
            _ => bail!("Download server returned HTTP {}.", res.status().as_u16()),
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create(true)
            .append(offset != 0)
            .truncate(offset == 0)
            .open(path)?;
        while let Some(chunk) = res.chunk().await.context("Download interrupted.")? {
            self.check()?;
            offset += chunk.len() as u64;
            ensure!(offset <= size, "The server exceeded the pinned file size.");
            out.write_all(&chunk)?;
            if self.last.elapsed() >= Duration::from_millis(120) {
                self.state("Downloading", offset);
            }
        }
        out.sync_all()?;
        drop(out);
        ensure!(offset == size, "Download interrupted. Resume to continue.");
        if sha256(path)? != expected {
            fs::remove_file(path)?;
            bail!("Download failed its SHA-256 check.")
        }
        self.done += size;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retired_models_remain_recognizable_but_cannot_be_queued() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = Profile::open(Some(dir.path().to_owned()))?;
        let pending = p.data.join("models/pending-use.json");
        for id in ["parakeet-110m", "whisper-turbo", "moonshine-base"] {
            let m = find(id).unwrap();
            assert!(m.retired());
            assert!(save_pending_selection(&p, Some(id)).is_err());
            crate::profile::write_private(&pending, &serde_json::to_vec(&json!({"id":id}))?)?;
            assert_eq!(pending_selection(&p)?, None);
            assert!(
                m.download(&p, &AtomicBool::new(true), |_| {})
                    .unwrap_err()
                    .to_string()
                    .contains("retired")
            );
        }
        assert!(!p.data.join("models/.download").exists());
        assert!(!find("distil-large-v3.5").unwrap().retired());
        Ok(())
    }

    #[test]
    fn setup_choice_survives_restart_without_queuing_a_download() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let open = || Profile::open(Some(dir.path().to_owned()));
        let p = open()?;
        let path = p.data.join("models/pending-use.json");
        assert_eq!(pending_selection(&p)?, None);
        for id in ["whisper-base", "whisper-small", "parakeet-v3"] {
            save_pending_selection(&p, Some(id))?;
            assert_eq!(pending_selection(&open()?)?.as_deref(), Some(id));
        }
        assert!(save_pending_selection(&p, Some("../unknown")).is_err());
        assert_eq!(pending_selection(&open()?)?.as_deref(), Some("parakeet-v3"));
        assert!(!p.data.join("models/.download").exists());
        save_pending_selection(&p, None)?;
        save_pending_selection(&p, None)?;
        assert!(!path.exists());
        for invalid in [r#"{"id":"../unknown"}"#, r#"{"id":true}"#, "incomplete"] {
            crate::profile::write_private(&path, invalid.as_bytes())?;
            assert_eq!(pending_selection(&open()?)?, None);
        }
        Ok(())
    }

    #[test]
    fn partial_rechecks_missing_staging_and_counts_each_weight_once() -> Result<()> {
        let root = tempfile::tempdir()?;
        let p = Profile::open(Some(root.path().to_owned()))?;
        let model = find("parakeet-v3").unwrap();
        let dir = p.data.join("models/.download").join(&model.id);
        assert_eq!(model.partial(&p), 0);
        assert!(!dir.exists());

        let install = dir.join("install");
        fs::create_dir_all(&install)?;
        let first = &model.files[0].path;
        let second = &model.files[1].path;
        fs::write(install.join(first), [0; 5])?;
        fs::write(dir.join(format!("{first}.part")), [0; 2])?;
        fs::write(install.join(second), [0; 1])?;
        fs::write(dir.join(format!("{second}.part")), [0; 3])?;
        let archive = dir.join("archive.tar.bz2.part");
        fs::write(&archive, [0; 7])?;
        assert_eq!(model.partial(&p), 8);
        fs::write(&archive, [0; 10])?;
        assert_eq!(model.partial(&p), 10);
        Ok(())
    }

    // Wait for the HTTP request before replying. An unsolicited response can
    // make the client discard the connection before it reads the first chunk.
    fn accept_request(server: &std::net::TcpListener) -> (std::net::TcpStream, String) {
        server.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut stream = loop {
            match server.accept() {
                Ok((stream, _)) => break stream,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("Expected a request on loopback: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = stream.read(&mut buf).unwrap();
            assert_ne!(n, 0, "Client closed before sending headers");
            request.extend_from_slice(&buf[..n]);
            if request.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let headers = String::from_utf8_lossy(&request).to_ascii_lowercase();
        (stream, headers)
    }

    /// A server that rejects every Range request with 502, like the
    /// Hugging Face Xet bridge, and serves the body only without one.
    fn range_rejecting_server(
        body: &'static [u8],
        expected: usize,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model.bin", server.local_addr().unwrap());
        let task = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..expected {
                let (mut stream, headers) = accept_request(&server);
                if headers.contains("\nrange:") {
                    write!(
                        stream,
                        "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                } else {
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .unwrap();
                    stream.write_all(body).unwrap();
                }
                requests.push(headers);
            }
            requests
        });
        (url, task)
    }

    fn fetch_with(client: &Client, url: &str, path: &Path, body: &[u8]) -> Result<()> {
        let stop = AtomicBool::new(false);
        let mut transfer = Transfer {
            runtime: &download_runtime()?,
            client,
            stop: &stop,
            report: &mut |_| {},
            total: body.len() as u64,
            done: 0,
            last: Instant::now(),
        };
        transfer.fetch(url, path, body.len() as u64, &sha256_bytes(body))
    }

    #[test]
    fn pause_interrupts_stalled_response() -> Result<()> {
        use std::net::TcpListener;
        use std::sync::mpsc;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stalled.part");
        let stop = AtomicBool::new(false);
        let (release, wait) = mpsc::channel();
        std::thread::scope(|scope| -> Result<()> {
            let flag = &stop;
            let file = &path;
            scope.spawn(move || {
                let (mut stream, _) = accept_request(&listener);
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\na")
                    .unwrap();
                let start = Instant::now();
                while file.metadata().map_or(0, |m| m.len()) == 0
                    && start.elapsed() < Duration::from_secs(3)
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                flag.store(true, Ordering::Release);
                let _ = wait.recv_timeout(Duration::from_secs(4));
            });
            let runtime = download_runtime()?;
            let client = Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(6))
                .build()?;
            let mut transfer = Transfer {
                runtime: &runtime,
                client: &client,
                stop: &stop,
                report: &mut |_| {},
                total: 5,
                done: 0,
                last: Instant::now(),
            };
            let error = transfer.fetch(&url, &path, 5, "").unwrap_err();
            release.send(())?;
            assert_eq!(error.to_string(), "Download paused.");
            assert_eq!(fs::read(&path)?, b"a");
            Ok(())
        })
    }

    #[test]
    fn fresh_download_omits_range_header() -> Result<()> {
        let body: &'static [u8] = b"fresh-download-body";
        let (url, task) = range_rejecting_server(body, 1);
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .build()?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("model.bin.part");
        let result = fetch_with(&client, &url, &path, body);
        let requests = task.join().unwrap();
        result?;
        assert_eq!(fs::read(&path)?, body);
        assert_eq!(requests.len(), 1);
        assert!(
            !requests[0].contains("\nrange:"),
            "fresh request sent Range"
        );
        Ok(())
    }

    #[test]
    fn rejected_resume_restarts_without_range_header() -> Result<()> {
        let body: &'static [u8] = b"0123456789abcdef";
        let (url, task) = range_rejecting_server(body, 2);
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .build()?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("model.bin.part");
        fs::write(&path, &body[..6])?;
        let result = fetch_with(&client, &url, &path, body);
        let requests = task.join().unwrap();
        result?;
        assert_eq!(fs::read(&path)?, body);
        assert_eq!(requests.len(), 2);
        assert!(
            requests[0].contains("\nrange: bytes=6-"),
            "resume sent no Range"
        );
        assert!(!requests[1].contains("\nrange:"), "retry sent Range");
        Ok(())
    }

    #[test]
    fn transfer_excludes_only_its_model_and_other_downloads() -> Result<()> {
        let root = tempfile::tempdir()?;
        let open = || Profile::open(Some(root.path().to_owned()));
        let p = open()?;
        let other = open()?;
        let a = find("parakeet-v3").unwrap();
        let b = find("parakeet-v2").unwrap();
        let transfer = a.download_locks(&p)?;
        assert!(b.download_locks(&other).is_err());
        assert!(a.verify(&other).is_err());
        assert!(a.cancel(&other).is_err());
        assert!(a.remove(&other, "").is_err());
        assert!(a.read_lock(&other).is_err());
        b.cancel(&other)?;
        let reader = b.read_lock(&other)?;
        let second = b.read_lock(&p)?;
        assert!(b.remove(&p, "").is_err());
        drop((reader, second));
        let mut cfg = p.load()?;
        cfg.stt.local_model = b.id.clone();
        cfg.stt.fallback = "local".into();
        p.save(&cfg)?;
        assert!(b.remove(&other, "").is_err());
        drop(transfer);
        b.download_locks(&other)?;
        Ok(())
    }

    #[test]
    fn verification_revokes_a_damaged_receipt_and_can_repair_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        let p = Profile::open(Some(root.path().to_owned()))?;
        let mut raw: Value = serde_json::from_str(include_str!("../assets/model_catalog.json"))?;
        let mut model: Model = serde_json::from_value(raw["models"][0].take())?;
        let other = catalog()
            .iter()
            .find(|m| m.id != model.id && !m.retired())
            .unwrap();
        let _transfer = other.download_locks(&p)?;
        model.files = vec![Weight {
            role: "model".into(),
            path: "test.bin".into(),
            bytes: 3,
            sha256: sha256_bytes(b"abc"),
        }];
        let dir = model.path(&p);
        private_dir(&dir)?;
        fs::write(dir.join("test.bin"), b"bad")?;
        assert!(!model.has_current_receipt(&p));
        let receipt = json!({
            "id":model.id,"catalog_version":CATALOG.version,"revision":model.revision,
            "files":model.files, "file_stats":stats(&dir, &model)?,
        });
        crate::profile::write_private(&dir.join("receipt.json"), &serde_json::to_vec(&receipt)?)?;
        assert!(model.installed(&p, false));
        assert_eq!(model.verify(&p)?["ok"], false);
        assert!(!model.installed(&p, false));
        assert!(model.has_current_receipt(&p));
        assert!(model.remove(&p, "").is_err());
        fs::write(dir.join("test.bin"), b"abc")?;
        assert!(!model.installed(&p, false));
        assert_eq!(model.verify(&p)?["ok"], true);
        assert!(model.installed(&p, true));
        let extra = dir.join("unrelated.txt");
        fs::write(&extra, b"keep")?;
        assert!(model.remove(&p, "").is_err());
        assert_eq!(fs::read(&extra)?, b"keep");
        fs::remove_file(extra)?;
        assert!(model.remove(&p, &model.id).is_err());
        assert!(model.installed(&p, true));
        model.revision.push_str("-changed");
        assert!(!model.has_current_receipt(&p));
        model
            .revision
            .truncate(model.revision.len() - "-changed".len());
        model.remove(&p, "")?;
        assert!(!dir.exists());
        Ok(())
    }

    #[test]
    fn catalog_has_flat_unique_files_and_pinned_https_sources() {
        let raw: Value =
            serde_json::from_str(include_str!("../assets/model_catalog.json")).unwrap();
        let mut ids = HashSet::new();
        assert_eq!(
            catalog().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            [
                "parakeet-v3",
                "parakeet-110m",
                "cohere-transcribe",
                "cohere-transcribe-2.0-nano",
                "cohere-transcribe-2.0",
                "whisper-turbo",
                "parakeet-v2",
                "canary-180m",
                "distil-large-v3.5",
                "whisper-base",
                "whisper-small",
                "whisper-large-v3",
                "moonshine-base",
                "miskal-en",
                "miskal-en-lm",
                "tinyasr-en-ru-uk",
                "tinyasr-en-es-it-pt",
                "tinyasr-hi-mr-ur",
                "tinyasr-fr-de",
                "tinyasr-ja",
                "tinyasr-am",
                "tinyasr-ar",
                "tinyasr-be",
                "tinyasr-bg-sr-hr-bs-sl-mk",
                "tinyasr-bn",
                "tinyasr-el",
                "tinyasr-en-fa",
                "tinyasr-en-km",
                "tinyasr-fa",
                "tinyasr-gu-bn-pa-si-or-as",
                "tinyasr-he",
                "tinyasr-hu-fi-et",
                "tinyasr-id-ms",
                "tinyasr-ka-hy",
                "tinyasr-kk-ky",
                "tinyasr-ko",
                "tinyasr-ku",
                "tinyasr-lt-lv",
                "tinyasr-mn",
                "tinyasr-my",
                "tinyasr-nl-sv-no-da-is-af",
                "tinyasr-pl-cs-sk",
                "tinyasr-ro-sq",
                "tinyasr-ta-te-kn-ml",
                "tinyasr-tg",
                "tinyasr-th-lo",
                "tinyasr-tk",
                "tinyasr-tr-az",
                "tinyasr-tt-ba",
                "tinyasr-uz",
                "tinyasr-vi",
                "tinyasr-yue",
                "tinyasr-zh",
            ]
        );
        for (m, original) in catalog().iter().zip(raw["models"].as_array().unwrap()) {
            assert!(ids.insert(&m.id));
            assert_eq!(m.disk_bytes, m.files.iter().map(|f| f.bytes).sum::<u64>());
            assert_eq!(json!(m.files), original["files"]);
            assert!(
                m.id.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
                    && !m.id.starts_with('.')
            );
            for w in &m.files {
                assert!(
                    w.bytes > 0
                        && w.sha256.len() == 64
                        && Path::new(&w.path).file_name().unwrap() == w.path.as_str()
                );
            }
            for s in &m.sources {
                let url = match s {
                    Source::Files { base } => {
                        assert!(base.contains(&format!("/resolve/{}/", m.revision)));
                        base
                    }
                    Source::Archive {
                        url, bytes, sha256, ..
                    } => {
                        assert!(*bytes > 0);
                        assert_eq!(sha256.len(), 64);
                        assert!(sha256.bytes().all(|b| b.is_ascii_hexdigit()));
                        url
                    }
                };
                assert!(url.starts_with("https://"));
            }
        }
        assert!(recommend("hi-IN").is_none());
    }

    #[test]
    fn lightweight_english_recommendation_when_memory_is_tight() {
        for lang in ["", "en"] {
            assert_eq!(
                super::recommend_for_resources(lang, 16000, 2418, 16),
                Some("whisper-base")
            );
            assert_eq!(
                super::recommend_for_resources(lang, 16000, 2500, 16),
                Some("parakeet-v3")
            );
            assert_eq!(super::recommend_for_resources(lang, 16000, 1800, 16), None);
        }
    }
}
