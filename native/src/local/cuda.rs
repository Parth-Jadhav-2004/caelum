//! Out-of-process acceleration keeps CUDA DLLs and driver failures separate
//! from the CPU decoder, microphone, window, and delivery target.
use super::*;
use crate::{
    audio::RATE,
    models::{self, nvidia},
};
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::Receiver,
    thread,
};

const MAX_AUDIO: usize = 600 * RATE * 2;
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
const PROVIDER: &[u8] = b"CAELUM_PROVIDER_READY";
const NO_MEMORY: &str = "CAELUM_MODEL_NO_MEMORY";
const READY: &[u8] = b"CAELUM_MODEL_READY";

pub(super) enum Decoder {
    Direct(Box<native::Decoder>),
    Accelerated(Box<Worker>),
}

impl Decoder {
    pub(super) fn load(p: &Profile, cfg: &Speech, stop: &AtomicBool) -> Result<Self> {
        let model = models::find(&cfg.local_model).ok_or(Failure::MissingModel)?;
        if !model.installed(p, false) {
            return Err(Failure::MissingModel);
        }
        // Avoid hashing the entire runtime when this model cannot fit.
        super::check_memory(model, models::memory_mb())?;
        if cfg.local_device != "cpu"
            && model.runtime != "transcribe-cpp-cohere"
            && nvidia::installed(p)
        {
            match Worker::start(p, cfg, model.runtime.starts_with("sherpa-"), stop) {
                Ok(worker) => return Ok(Self::Accelerated(worker)),
                Err(e)
                    if cfg.local_device == "gpu"
                        || matches!(e, Failure::Cancelled | Failure::NoMemory) =>
                {
                    return Err(e);
                }
                Err(_) => {
                    check(stop)?;
                }
            }
            return Self::cpu(p, cfg);
        }
        native::Decoder::load(p, cfg, false).map(|engine| Self::Direct(Box::new(engine)))
    }

    fn cpu(p: &Profile, cfg: &Speech) -> Result<Self> {
        let fallback = Speech {
            local_device: "cpu".into(),
            ..cfg.clone()
        };
        let mut decoder = native::Decoder::load(p, &fallback, false)?;
        // Keep Auto as the cache key. A later switch to GPU must reload.
        decoder.cfg.local_device = cfg.local_device.clone();
        Ok(Self::Direct(Box::new(decoder)))
    }

    pub(super) fn matches(&self, cfg: &Speech) -> bool {
        match self {
            Self::Direct(local) => local.matches(cfg),
            Self::Accelerated(w) => {
                !w.failed && w.spec == Spec::from(cfg) && w.preference == cfg.local_device
            }
        }
    }
    pub(super) fn status(&self) -> Loaded {
        match self {
            Self::Direct(local) => local.status(),
            Self::Accelerated(w) => Loaded {
                id: w.spec.model.clone(),
                device: "cuda".into(),
                decode_ms: 0.,
                worker_peak_mb: w.peak_mb,
            },
        }
    }
    pub(super) fn decode(&mut self, pcm: &[i16], stop: &AtomicBool) -> Result<Transcript> {
        match self {
            Self::Direct(local) => local.decode(pcm, stop),
            Self::Accelerated(w) => {
                let result = w.decode(pcm, stop);
                if result.is_err() && w.preference == "auto" {
                    check(stop)?;
                    let mut cfg = w.spec.speech();
                    cfg.local_device = "auto".into();
                    *self = Self::cpu(&w.profile, &cfg)?;
                    return self.decode(pcm, stop);
                }
                result
            }
        }
    }
}

// No online configuration, cleanup prompt or credentials enter the worker.
#[derive(Serialize, Deserialize, PartialEq)]
struct Spec {
    model: String,
    threads: u32,
    language: String,
    vocabulary: String,
}
impl From<&Speech> for Spec {
    fn from(s: &Speech) -> Self {
        Self {
            model: s.local_model.clone(),
            threads: s.local_threads,
            language: s.language.clone(),
            vocabulary: s.vocabulary.clone(),
        }
    }
}
impl Spec {
    fn speech(&self) -> Speech {
        Speech {
            engine: "local".into(),
            local_device: "gpu".into(),
            local_model: self.model.clone(),
            local_threads: self.threads,
            language: self.language.clone(),
            vocabulary: self.vocabulary.clone(),
            ..Speech::default()
        }
    }
}

fn write_frame(mut out: impl Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(bytes)?;
    out.flush()
}
fn read_frame(mut input: impl Read, max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 4];
    if input.read(&mut header[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut header[1..])?;
    let size = u32::from_le_bytes(header) as usize;
    if size > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

fn wait<T>(rx: &Receiver<T>, stop: &AtomicBool, failure: Failure) -> Result<T> {
    loop {
        check(stop)?;
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(answer) => return Ok(answer),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => return Err(failure),
        }
    }
}

// An ORT session can announce availability of the execution provider and
// still silently put every node on CPU. Require actual placement for both
// the tiny probe graph and the requested model. Discard all raw diagnostics.
#[derive(Default)]
struct Placement {
    placed: bool,
    failed: bool,
    probe: bool,
}
impl Placement {
    fn observe(&mut self, line: &[u8], sherpa: bool) -> Option<Result<()>> {
        let line = line.trim_ascii();
        if line == PLACED {
            self.placed = true;
        } else if line == PROVIDER {
            self.probe = self.placed && !self.failed;
            self.placed = false;
        } else if line == READY {
            return Some(if !self.failed && (!sherpa || self.probe && self.placed) {
                Ok(())
            } else {
                Err(Failure::LocalSetup)
            });
        } else if line == NO_MEMORY.as_bytes() {
            return Some(Err(Failure::NoMemory));
        } else {
            let s = String::from_utf8_lossy(line);
            if s.contains("Fallback to cpu") {
                self.failed = true;
            }
            if s.contains("VerifyEachNodeIsAssignedToAnEp") && positive_placement(&s) {
                self.placed = true;
            }
        }
        None
    }
}

#[derive(Serialize, Deserialize)]
struct Reply {
    transcript: Transcript,
    peak_mb: Option<f64>,
}

pub(super) struct Worker {
    child: Child,
    spec: Spec,
    profile: Profile,
    preference: String,
    input: Sender<Vec<u8>>,
    output: Receiver<Reply>,
    peak_mb: Option<f64>,
    failed: bool,
    _scratch: tempfile::TempDir,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    fn start(p: &Profile, cfg: &Speech, sherpa: bool, stop: &AtomicBool) -> Result<Box<Self>> {
        nvidia::verify_for_execution(p).map_err(|_| Failure::LocalSetup)?;
        check(stop)?;
        let (mut w, ready) = Self::spawn(p, cfg, sherpa).map_err(|_| Failure::LocalSetup)?;
        wait(&ready, stop, Failure::LocalSetup)??;
        w.failed = false;
        Ok(w)
    }

    fn spawn(
        p: &Profile,
        cfg: &Speech,
        sherpa: bool,
    ) -> anyhow::Result<(Box<Self>, Receiver<Result<()>>)> {
        let exe = std::env::current_exe()?;
        let app = exe.parent().context("Missing application directory.")?;
        let root = std::path::absolute(nvidia::directory(p).join("lib"))?;
        let scratch = tempfile::Builder::new().prefix("caelum-cuda-").tempdir()?;
        std::fs::write(
            scratch.path().join("cuda.conf"),
            "LogSeverityLevel=0\narena_extend_strategy=kSameAsRequested\ncudnn_conv_algo_search=DEFAULT\n",
        )?;
        let mut cmd = Command::new(&exe);
        cmd.current_dir(scratch.path())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in [
            "SystemRoot",
            "WINDIR",
            "APPDATA",
            "LOCALAPPDATA",
            "USERPROFILE",
            "TEMP",
            "TMP",
            "TMPDIR",
            "HOME",
            "LANG",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "CUDA_VISIBLE_DEVICES",
            "OMP_NUM_THREADS",
        ] {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
            cmd.env("PATH", std::env::join_paths([root.as_path(), app])?);
        }
        #[cfg(unix)]
        cmd.env(
            "LD_LIBRARY_PATH",
            std::env::join_paths([root.as_path(), app, &app.join("../lib/caelum")])?,
        );
        if p.isolated {
            cmd.arg("--profile").arg(std::path::absolute(
                p.data.parent().context("Missing profile.")?,
            )?);
        }
        cmd.arg("--nvidia-worker");
        let spec = Spec::from(cfg);
        let init = serde_json::to_vec(&spec)?;
        let child = cmd.spawn()?;
        let (input, requests) = mpsc::channel::<Vec<u8>>();
        let (reply, output) = mpsc::channel();
        let (tx, ready) = mpsc::channel();
        let mut w = Box::new(Self {
            child,
            spec,
            profile: p.clone(),
            preference: cfg.local_device.clone(),
            failed: true,
            input,
            output,
            peak_mb: None,
            _scratch: scratch,
        });
        let mut stdin = w.child.stdin.take().context("Missing CUDA pipe.")?;
        let mut stdout = BufReader::new(w.child.stdout.take().context("Missing CUDA output.")?);
        let stderr = w.child.stderr.take().context("Missing CUDA status.")?;
        thread::spawn(move || {
            let mut diagnostics = BufReader::new(stderr);
            let mut placement = Placement::default();
            let mut line = Vec::new();
            loop {
                line.clear();
                let Ok(1..) = diagnostics
                    .by_ref()
                    .take(64 * 1024)
                    .read_until(b'\n', &mut line)
                else {
                    return;
                };
                if let Some(placed) = placement.observe(&line, sherpa) {
                    let _ = tx.send(placed);
                    let _ = io::copy(&mut diagnostics, &mut io::sink());
                    return;
                }
            }
        });
        // Blocking pipe I/O never owns the Child. Cancellation can always kill
        // the process, even while a driver is stuck loading or decoding.
        thread::spawn(move || {
            if write_frame(&mut stdin, &init).is_err() {
                return;
            }
            for bytes in requests {
                if write_frame(&mut stdin, &bytes).is_err() {
                    break;
                }
                let Ok(Some(bytes)) = read_frame(&mut stdout, MAX_MESSAGE) else {
                    break;
                };
                let Ok(text) = serde_json::from_slice::<Reply>(&bytes) else {
                    break;
                };
                if reply.send(text).is_err() {
                    break;
                }
            }
        });
        Ok((w, ready))
    }

    fn decode(&mut self, pcm: &[i16], stop: &AtomicBool) -> Result<Transcript> {
        let result = (|| {
            if pcm.len() > MAX_AUDIO / 2 {
                return Err(Failure::LocalDecode);
            }
            let bytes = pcm.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<_>>();
            self.input.send(bytes).map_err(|_| Failure::LocalDecode)?;
            let reply = wait(&self.output, stop, Failure::LocalDecode)?;
            self.peak_mb = reply.peak_mb;
            Ok(reply.transcript)
        })();
        if result.is_err() {
            self.failed = true;
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        result
    }
}

// Some Windows builds send the default ONNX logger to the debugger. Register
// a process-local logger before sherpa creates its first session instead. The
// only retained information is one placement bit per graph group.
static ON_GPU: AtomicBool = AtomicBool::new(false);
const PLACED: &[u8] = b"CAELUM_CUDA_PLACED";

fn positive_placement(message: &str) -> bool {
    message
        .split_once("placed on [CUDAExecutionProvider]. Number of nodes: ")
        .is_some_and(|(_, tail)| {
            tail.as_bytes()
                .first()
                .is_some_and(|c| matches!(c, b'1'..=b'9'))
        })
}

unsafe extern "system" fn ort_message(
    _data: *mut std::ffi::c_void,
    _level: ort_sys::OrtLoggingLevel,
    _category: *const std::ffi::c_char,
    _id: *const std::ffi::c_char,
    _location: *const std::ffi::c_char,
    message: *const std::ffi::c_char,
) {
    if message.is_null() {
        return;
    }
    // ORT provides a NUL-terminated message only for this callback's lifetime.
    let bytes = unsafe { std::ffi::CStr::from_ptr(message) };
    if bytes.to_str().is_ok_and(positive_placement) {
        ON_GPU.store(true, std::sync::atomic::Ordering::Release);
    }
}

pub(super) fn report_placement() {
    if ON_GPU.swap(false, std::sync::atomic::Ordering::AcqRel) {
        eprintln!("\nCAELUM_CUDA_PLACED");
    }
}

struct Monitor {
    env: *mut ort_sys::OrtEnv,
    release: unsafe extern "system" fn(*mut ort_sys::OrtEnv),
    _library: libloading::Library,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        // The decoder is destroyed first. The function pointer stays valid
        // until the DLL handle below is dropped.
        unsafe { (self.release)(self.env) }
    }
}
impl Monitor {
    fn new(root: &Path) -> anyhow::Result<Self> {
        let dll = if cfg!(windows) {
            "onnxruntime.dll"
        } else {
            "libonnxruntime.so"
        };
        // The optional bundles pin ORT 1.28.x. Resolve the matching, versioned
        // C API from that exact library, independently of the bundled CPU copy.
        unsafe {
            let lib = libloading::Library::new(root.join(dll))?;
            let base = lib.get::<unsafe extern "system" fn() -> *const ort_sys::OrtApiBase>(
                b"OrtGetApiBase\0",
            )?();
            let base = base.as_ref().context("Missing ONNX Runtime base API.")?;
            let api = (base.GetApi)(ort_sys::ORT_API_VERSION)
                .as_ref()
                .context("Unexpected ONNX Runtime API.")?;
            let mut env = std::ptr::null_mut();
            let status = (api.CreateEnvWithCustomLogger)(
                ort_message,
                std::ptr::null_mut(),
                ort_sys::OrtLoggingLevel::ORT_LOGGING_LEVEL_VERBOSE,
                c"caelum".as_ptr(),
                &mut env,
            );
            if !status.0.is_null() {
                (api.ReleaseStatus)(status.0);
                anyhow::bail!("Could not start the ONNX Runtime monitor.")
            }
            ensure!(!env.is_null(), "Missing ONNX environment.");
            let monitor = Self {
                env,
                release: api.ReleaseEnv,
                _library: lib,
            };
            let status = (api.DisableTelemetryEvents)(env);
            if !status.0.is_null() {
                (api.ReleaseStatus)(status.0);
                anyhow::bail!("Could not configure offline recognition.")
            }
            Ok(monitor)
        }
    }
}

fn cuda_runtime(root: &Path) -> anyhow::Result<libloading::Library> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::LibraryLoader::*;
        let wide = root
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        // Applies only to this short-lived process, including delayed cuDNN
        // sub-library loads. Never search the user's working directory.
        unsafe {
            ensure!(
                SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) != 0,
                "CUDA DLL search unavailable."
            );
            ensure!(
                !AddDllDirectory(wide.as_ptr()).is_null(),
                "CUDA library directory unavailable."
            );
        }
    }
    let filename = if cfg!(windows) {
        "cudart64_12.dll"
    } else {
        "libcudart.so.12"
    };
    // The CUDA Runtime C ABI exposes cudaGetDeviceCount(int*). Keep the
    // checked library loaded for the full lifetime of the worker.
    unsafe {
        let library = libloading::Library::new(root.join(filename))?;
        let count =
            library.get::<unsafe extern "system" fn(*mut i32) -> i32>(b"cudaGetDeviceCount\0")?;
        let mut n = 0;
        ensure!(count(&mut n) == 0 && n > 0, "No CUDA device is available.");
        Ok(library)
    }
}

#[doc(hidden)]
pub fn run_worker(p: &Profile) -> anyhow::Result<()> {
    let mut reader = BufReader::new(io::stdin().lock());
    let mut writer = io::stdout().lock();
    let spec: Spec = serde_json::from_slice(
        &read_frame(&mut reader, MAX_MESSAGE)?.context("Missing worker request.")?,
    )?;
    ensure!(
        models::find(&spec.model).is_some_and(|m| m.runtime != "transcribe-cpp-cohere")
            && spec.threads <= 256,
        "Invalid worker request."
    );
    ensure!(
        nvidia::installed(p),
        "Install or repair the NVIDIA runtime."
    );
    let _runtime = cuda_runtime(&nvidia::directory(p).join("lib"))?;
    let _monitor = if models::find(&spec.model).is_some_and(|m| m.runtime.starts_with("sherpa-")) {
        Some(Monitor::new(&nvidia::directory(p).join("lib"))?)
    } else {
        None
    };
    let mut decoder = native::Decoder::load(p, &spec.speech(), true).inspect_err(|err| {
        if *err == Failure::NoMemory {
            eprintln!("\n{NO_MEMORY}");
        }
    })?;
    report_placement();
    ensure!(
        decoder.status().device == "cuda",
        "CUDA execution unavailable."
    );
    eprintln!("\nCAELUM_MODEL_READY");
    while let Some(bytes) = read_frame(&mut reader, MAX_AUDIO)? {
        ensure!(bytes.len().is_multiple_of(2), "Invalid audio frame.");
        let pcm = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect::<Vec<_>>();
        let t = decoder.decode(&pcm, &AtomicBool::new(false))?;
        let encoded = serde_json::to_vec(&Reply {
            transcript: t,
            peak_mb: models::peak_rss_mb(),
        })?;
        ensure!(encoded.len() <= MAX_MESSAGE, "Oversized GPU result.");
        write_frame(&mut writer, &encoded)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_needs_positive_node_placement_on_both_graphs() {
        let positive=b"VerifyEachNodeIsAssignedToAnEp] All nodes placed on [CUDAExecutionProvider]. Number of nodes: 18";
        let cpu=b"VerifyEachNodeIsAssignedToAnEp] All nodes placed on [CPUExecutionProvider]. Number of nodes: 2";
        for (probe, model, ok) in [
            (&positive[..], &positive[..], true),
            (cpu, positive, false),
            (positive, cpu, false),
        ] {
            let mut placement = Placement::default();
            for line in [probe, PROVIDER, model] {
                assert_eq!(placement.observe(line, true), None);
            }
            assert_eq!(
                placement.observe(READY, true),
                Some(if ok { Ok(()) } else { Err(Failure::LocalSetup) })
            );
        }
        let mut p = Placement::default();
        for line in [
            &positive[..],
            PROVIDER,
            positive,
            b"CUDA unavailable. Fallback to cpu",
        ] {
            p.observe(line, true);
        }
        assert_eq!(p.observe(READY, true), Some(Err(Failure::LocalSetup)));
    }
    #[test]
    fn a_worker_memory_refusal_survives_the_process_boundary() {
        for sherpa in [true, false] {
            let mut p = Placement::default();
            assert_eq!(p.observe(b"unrelated error", sherpa), None);
            assert_eq!(
                p.observe(NO_MEMORY.as_bytes(), sherpa),
                Some(Err(Failure::NoMemory))
            );
        }
    }
    #[test]
    fn frames_are_bounded_and_incomplete_audio_is_rejected() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, b"abcd").unwrap();
        assert_eq!(read_frame(&bytes[..], 4).unwrap().unwrap(), b"abcd");
        assert!(read_frame(&bytes[..], 3).is_err());
        for n in 1..bytes.len() {
            assert!(read_frame(&bytes[..n], 4).is_err());
        }
        assert!(read_frame(&[][..], 4).unwrap().is_none());
    }
    #[test]
    fn worker_never_receives_online_settings() {
        let cfg = Speech {
            base_url: "https://must-never-be-forwarded.invalid".into(),
            key_env: "NOT_A_WORKER_KEY".into(),
            ..Speech::default()
        };
        let spec = serde_json::to_string(&Spec::from(&cfg)).unwrap();
        assert!(!spec.contains(&cfg.base_url));
        assert!(!spec.contains(&cfg.key_env));
    }
}
