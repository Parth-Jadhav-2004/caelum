//! All native model lifetimes, including loading, swaps, cancellation and idle
//! eviction, are confined to one worker. No provider keys reach this module.
use crate::{
    config::{Config, Speech},
    online::{Failure, Transcript, check},
    profile::Profile,
};
use std::{
    sync::atomic::AtomicBool,
    sync::{
        Arc, Mutex, Weak,
        mpsc::{self, Sender},
    },
    time::Duration,
};

type Result<T> = std::result::Result<T, Failure>;
#[derive(Clone, Debug, Default)]
pub struct Loaded {
    pub id: String,
    pub device: String,
    pub decode_ms: f64,
    pub worker_peak_mb: Option<f64>,
}
#[derive(Clone)]
pub struct Local {
    sender: Sender<WorkerMessage>,
    status: Arc<Residency>,
    changes: async_channel::Receiver<()>,
}

enum WorkerMessage {
    Run(Box<Request>),
    Configure(Box<Speech>),
    Unload,
}

#[derive(Default)]
enum ModelState {
    #[default]
    Cold,
    Loaded(Loaded),
    Released(String),
}

// The desktop only needs the newest state. Wake it when the model changes
// or is released, even when the main window is hidden and there is no session.
struct Residency {
    current: Mutex<ModelState>,
    changed: async_channel::Sender<()>,
}

impl Residency {
    fn publish(&self, loaded: Loaded) {
        let mut current = self.current.lock().unwrap();
        let changed = !matches!(&*current, ModelState::Loaded(old) if old.id == loaded.id && old.device == loaded.device);
        *current = ModelState::Loaded(loaded);
        if changed {
            let _ = self.changed.try_send(());
        }
    }

    fn release(&self) {
        let mut current = self.current.lock().unwrap();
        if let ModelState::Loaded(old) = &*current {
            *current = ModelState::Released(old.id.clone());
            let _ = self.changed.try_send(());
        }
    }
}

fn idle_timeout(cfg: &Speech) -> Option<Duration> {
    (cfg.local_idle_seconds > 0).then(|| Duration::from_secs(cfg.local_idle_seconds.into()))
}

enum Completion {
    // This request has neither samples nor access to a provider. The first
    // normal decode for the same recording consumes the outcome.
    Warm,
    Reply {
        recording: Weak<AtomicBool>,
        tx: Sender<Result<Transcript>>,
    },
}

#[derive(Default)]
struct Preparation {
    // A recording gets a fresh cancellation flag. A Weak pointer identifies
    // that one recording without extending its lifetime or retaining audio.
    recording: Weak<AtomicBool>,
    failure: Option<Failure>,
}
impl Preparation {
    fn active(&self) -> bool {
        self.failure.is_none()
            && self
                .recording
                .upgrade()
                .is_some_and(|cancelled| check(&cancelled).is_ok())
    }
    fn begin(&mut self, completion: &Completion, stop: &AtomicBool) -> Result<()> {
        // A reply can time out while its warm-up is still running. The
        // original recording stays alive for Retry, so release its reservation
        // first, even when the queued worker request has been cancelled.
        let prepared = match completion {
            Completion::Warm => Ok(()),
            Completion::Reply { recording, .. } => self.consume(recording),
        };
        check(stop)?;
        prepared
    }
    fn consume(&mut self, recording: &Weak<AtomicBool>) -> Result<()> {
        if self.recording.ptr_eq(recording) {
            let initial = std::mem::take(self);
            // Available RAM can recover while the user speaks. Let Decoder::load
            // enforce the same memory limits again at release.
            if let Some(problem) = initial.failure
                && problem != Failure::NoMemory
            {
                return Err(problem);
            }
        }
        Ok(())
    }
}

struct Request {
    cfg: Speech,
    clip: Option<Clip>,
    stop: Arc<AtomicBool>,
    completion: Completion,
}
struct Clip {
    samples: Arc<Vec<i16>>,
    silence_dbfs: f64,
}
impl Clip {
    // This is the whole-clip gate used by the offline engine. Short peaks
    // can pass the live speech-duration gate while the recording as a whole
    // is still below the configured threshold.
    fn audible(&self) -> bool {
        if self.samples.is_empty() {
            return false;
        }
        let energy: u64 = self
            .samples
            .iter()
            .map(|&x| {
                let sample = i64::from(x);
                (sample * sample) as u64
            })
            .sum();
        let rms = (energy as f64 / self.samples.len() as f64).sqrt() / 32768.;
        20. * rms.max(1e-9).log10() > self.silence_dbfs
    }
}

impl Local {
    pub fn new(p: Profile) -> Self {
        let (sender, rx) = mpsc::channel();
        let (changed, changes) = async_channel::bounded(1);
        let status = Arc::new(Residency {
            current: Mutex::default(),
            changed,
        });
        let worker = status.clone();
        std::thread::spawn(move || {
            let mut decoder: Option<Decoder> = None;
            let mut idle = None;
            let mut preparation = Preparation::default();
            loop {
                let message = match idle {
                    Some(timeout) => match rx.recv_timeout(timeout) {
                        Ok(message) => message,
                        Err(mpsc::RecvTimeoutError::Timeout) if preparation.active() => continue,
                        Err(mpsc::RecvTimeoutError::Timeout) => WorkerMessage::Unload,
                        Err(_) => break,
                    },
                    None => match rx.recv() {
                        Ok(message) => message,
                        Err(_) => break,
                    },
                };
                let request = match message {
                    WorkerMessage::Run(request) => *request,
                    WorkerMessage::Configure(cfg)
                        if (cfg.engine == "local" || cfg.fallback == "local")
                            && decoder.as_ref().is_some_and(|d| d.matches(&cfg)) =>
                    {
                        idle = idle_timeout(&cfg);
                        continue;
                    }
                    WorkerMessage::Configure(_) | WorkerMessage::Unload => {
                        preparation = Preparation::default();
                        decoder = None;
                        worker.release();
                        idle = None;
                        continue;
                    }
                };
                let Request {
                    cfg,
                    clip,
                    stop,
                    completion,
                } = request;
                let result = (|| {
                    preparation.begin(&completion, &stop)?;
                    if cfg.local_model.is_empty() {
                        return Err(Failure::MissingModel);
                    }
                    if !decoder.as_ref().is_some_and(|d| d.matches(&cfg)) {
                        let candidate = Decoder::load(&p, &cfg, &stop)?;
                        check(&stop)?;
                        decoder = Some(candidate);
                    }
                    let d = decoder.as_mut().ok_or(Failure::LocalSetup)?;
                    idle = idle_timeout(&cfg);
                    worker.publish(d.status());
                    // Gate before either the in-process decoder or the CUDA
                    // worker receives the samples, including on fallback.
                    let Some(clip) = clip.filter(Clip::audible) else {
                        return Ok(Transcript::default());
                    };
                    check(&stop)?;
                    let began = std::time::Instant::now();
                    let t = d.decode(&clip.samples, &stop)?;
                    check(&stop)?;
                    let mut loaded = d.status();
                    loaded.decode_ms = began.elapsed().as_secs_f64() * 1000.;
                    if !t.text.is_empty() {
                        let _ = save_stats(&p, &loaded);
                    }
                    worker.publish(loaded);
                    Ok(t)
                })();
                match completion {
                    Completion::Warm => {
                        preparation = Preparation {
                            recording: Arc::downgrade(&stop),
                            failure: result.err(),
                        };
                    }
                    Completion::Reply { tx, .. } => {
                        let _ = tx.send(result);
                    }
                }
            }
        });
        Self {
            sender,
            status,
            changes,
        }
    }
    /// A stopped service should not keep a decoder or CUDA worker resident.
    pub fn unload(&self) {
        let _ = self.sender.send(WorkerMessage::Unload);
    }
    /// Apply a new memory limit without loading a model or waiting for speech.
    pub fn configure(&self, cfg: &Speech) {
        let _ = self
            .sender
            .send(WorkerMessage::Configure(Box::new(cfg.clone())));
    }
    pub fn changes(&self) -> async_channel::Receiver<()> {
        self.changes.clone()
    }
    pub fn released(&self, id: &str) -> bool {
        matches!(&*self.status.current.lock().unwrap(), ModelState::Released(previous) if previous == id)
    }
    pub fn loaded(&self) -> Option<Loaded> {
        match &*self.status.current.lock().unwrap() {
            ModelState::Loaded(loaded) => Some(loaded.clone()),
            _ => None,
        }
    }
    /// Verification and model loading can overlap live speech on the
    /// existing worker. Neither a failure nor cancellation starts a retry.
    pub(crate) fn begin_recording(&self, cfg: &Speech, stop: &Arc<AtomicBool>) {
        let _ = self.sender.send(WorkerMessage::Run(Box::new(Request {
            cfg: cfg.clone(),
            clip: None,
            stop: stop.clone(),
            completion: Completion::Warm,
        })));
    }

    pub fn prepare(&self, cfg: &Speech, stop: Arc<AtomicBool>) -> Result<()> {
        self.request(cfg, None, stop).map(|_| ())
    }

    pub fn transcribe(
        &self,
        cfg: &Config,
        samples: Arc<Vec<i16>>,
        stop: Arc<AtomicBool>,
    ) -> Result<Transcript> {
        let clip = Clip {
            samples,
            silence_dbfs: cfg.app.silence_dbfs,
        };
        self.request(&cfg.stt, Some(clip), stop)
    }

    fn request(
        &self,
        cfg: &Speech,
        clip: Option<Clip>,
        stop: Arc<AtomicBool>,
    ) -> Result<Transcript> {
        let (reply, rx) = mpsc::channel();
        let deadline =
            std::time::Instant::now() + Duration::from_secs_f64(cfg.local_timeout_seconds);
        let worker_stop = Arc::new(AtomicBool::new(false));
        self.sender
            .send(WorkerMessage::Run(Box::new(Request {
                cfg: cfg.clone(),
                clip,
                stop: worker_stop.clone(),
                completion: Completion::Reply {
                    recording: Arc::downgrade(&stop),
                    tx: reply,
                },
            })))
            .map_err(|_| Failure::LocalSetup)?;
        loop {
            if std::time::Instant::now() >= deadline
                || stop.load(std::sync::atomic::Ordering::Acquire)
            {
                worker_stop.store(true, std::sync::atomic::Ordering::Release);
                check(&stop)?;
                return Err(Failure::LocalTimeout);
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(res) => return res,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(_) => return Err(Failure::LocalSetup),
            }
        }
    }
}
fn save_stats(p: &Profile, loaded: &Loaded) -> anyhow::Result<()> {
    let path = p.data.join("models/stats.json");
    let mut map = crate::profile::read_private(&path, true)?
        .and_then(|b| serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&b).ok())
        .unwrap_or_default();
    map.insert(
        loaded.id.clone(),
        serde_json::json!({"decode_ms":loaded.decode_ms}),
    );
    crate::profile::write_private(&path, &serde_json::to_vec(&map)?)
}

#[cfg(not(feature = "local"))]
struct Decoder;
#[cfg(not(feature = "local"))]
impl Decoder {
    fn matches(&self, _: &Speech) -> bool {
        false
    }
    fn load(_: &Profile, _: &Speech, _: &AtomicBool) -> Result<Self> {
        Err(Failure::LocalSetup)
    }
    fn decode(&mut self, _: &[i16], _: &AtomicBool) -> Result<Transcript> {
        Err(Failure::LocalSetup)
    }
    fn status(&self) -> Loaded {
        Loaded::default()
    }
}

#[cfg(feature = "local")]
mod cuda;
#[cfg(feature = "local")]
mod miskal;
#[cfg(feature = "local")]
use cuda::Decoder;
#[cfg(feature = "local")]
pub use cuda::run_worker;

#[cfg(feature = "local")]
fn check_memory(model: &crate::models::Model, (total, available): (u64, u64)) -> Result<()> {
    if total < model.min_mem_total_mb || available != 0 && available < model.min_ram_available_mb {
        return Err(Failure::NoMemory);
    }
    Ok(())
}

#[cfg(feature = "local")]
mod native {
    use super::*;
    use crate::{
        audio::RATE,
        models::{self, Model},
        online::Word,
    };
    use sherpa_onnx::{
        OfflineRecognizer, OfflineRecognizerConfig, SileroVadModelConfig, VadModelConfig,
        VoiceActivityDetector,
    };
    use std::{collections::HashSet, io::Write, path::Path};
    use transcribe_cpp::{
        Backend, ModelOptions, RunOptions, SessionOptions, TimestampKind, TranscriptStyle,
    };

    pub(super) struct Decoder {
        pub(super) cfg: Speech,
        device: String,
        vad: VoiceActivityDetector,
        recognizer: Recognizer,
        limit: usize,
        language: String,
    }
    enum Recognizer {
        Sherpa {
            decoder: OfflineRecognizer,
            transducer: bool,
        },
        Cohere(transcribe_cpp::Session),
        Miskal(Box<super::miskal::Miskal>),
        #[cfg(feature = "whisper")]
        Whisper(Box<crate::whisper::Whisper>),
    }
    impl Decoder {
        pub(super) fn matches(&self, cfg: &Speech) -> bool {
            self.cfg.local_model == cfg.local_model
                && self.cfg.local_device == cfg.local_device
                && self.cfg.local_threads == cfg.local_threads
                && self.cfg.vocabulary == cfg.vocabulary
                && self.cfg.language == cfg.language
        }
        pub(super) fn status(&self) -> Loaded {
            Loaded {
                id: self.cfg.local_model.clone(),
                device: self.device.clone(),
                decode_ms: 0.,
                worker_peak_mb: None,
            }
        }
        pub(super) fn load(p: &Profile, cfg: &Speech, cuda: bool) -> Result<Self> {
            let model = models::find(&cfg.local_model).ok_or(Failure::MissingModel)?;
            let _files = model.read_lock(p).map_err(|_| Failure::LocalSetup)?;
            if !model.installed(p, false) {
                return Err(Failure::MissingModel);
            }
            if !models::supported() || !model.installed(p, true) {
                return Err(Failure::LocalSetup);
            }
            // The machine may have lost headroom while verifying the files.
            check_memory(model, models::memory_mb())?;
            let mut language = cfg
                .language
                .split(['-', '_'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !language.is_empty() && !model.languages.iter().any(|l| l == &language || l == "*") {
                return Err(Failure::UnsupportedLanguage);
            }
            if language.is_empty() && !model.auto_language {
                language = "en".into();
            }
            let dir = model.path(p);
            let threads = if cfg.local_threads == 0 {
                models::logical_cores().saturating_sub(1).clamp(1, 4) as i32
            } else {
                cfg.local_threads as i32
            };
            #[cfg(windows)]
            runtime(cuda.then(|| crate::models::nvidia::directory(p).join("lib")))
                .map_err(|_| Failure::LocalSetup)?;
            let vad = detector_with("cpu").map_err(|_| Failure::LocalSetup)?;
            let (recognizer, device, limit) = match model.runtime.as_str() {
                "miskal" => {
                    if cfg.local_device == "gpu" {
                        return Err(Failure::LocalSetup);
                    }
                    let engine = super::miskal::Miskal::load(model, &dir, threads as usize)
                        .map_err(|_| Failure::LocalSetup)?;
                    (Recognizer::Miskal(Box::new(engine)), "cpu".into(), 30)
                }
                "transcribe-cpp-cohere" => {
                    #[cfg(all(windows, feature = "packaged-speech"))]
                    {
                        static COHERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        load_libraries(&COHERE, None, &["transcribe.dll"])
                            .map_err(|_| Failure::LocalSetup)?;
                    }
                    // The packaged Vulkan build discovers its CPU and GPU
                    // backends alongside transcribe.dll. The statically linked
                    // build uses the same API with built-in backends.
                    static BACKENDS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if !BACKENDS.get_or_init(|| {
                        transcribe_cpp::disable_logging();
                        transcribe_cpp::init_backends_default().is_ok()
                    }) {
                        return Err(Failure::LocalSetup);
                    }
                    let path = model
                        .file(&dir, "model")
                        .map_err(|_| Failure::MissingModel)?;
                    let requested = match cfg.local_device.as_str() {
                        "gpu" => Backend::Vulkan,
                        "cpu" => Backend::Cpu,
                        _ => Backend::Auto,
                    };
                    let load = |backend| {
                        transcribe_cpp::Model::load_with(
                            &path,
                            &ModelOptions {
                                backend,
                                ..Default::default()
                            },
                        )
                    };
                    let model = load(requested)
                        .or_else(|e| {
                            if requested == Backend::Auto {
                                load(Backend::Cpu)
                            } else {
                                Err(e)
                            }
                        })
                        .map_err(|_| Failure::LocalSetup)?;
                    let session = model
                        .session_with(&SessionOptions {
                            n_threads: threads,
                            ..Default::default()
                        })
                        .map_err(|_| Failure::LocalSetup)?;
                    (Recognizer::Cohere(session), model.backend(), 35)
                }
                "faster-whisper" => {
                    #[cfg(feature = "whisper")]
                    {
                        #[cfg(all(windows, feature = "packaged-speech"))]
                        {
                            static WHISPER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                            load_libraries(&WHISPER, None, &["ctranslate2.dll"])
                                .map_err(|_| Failure::LocalSetup)?;
                        }
                        let whisper = crate::whisper::Whisper::load(&dir, threads, cfg)
                            .map_err(|_| Failure::LocalSetup)?;
                        let device = whisper.device().into();
                        (Recognizer::Whisper(Box::new(whisper)), device, 30)
                    }
                    #[cfg(not(feature = "whisper"))]
                    {
                        return Err(Failure::LocalSetup);
                    }
                }
                _ => {
                    if cfg.local_device == "gpu" && !cuda {
                        return Err(Failure::LocalSetup);
                    }
                    if cuda {
                        let probe =
                            detector_with("cuda:cuda.conf").map_err(|_| Failure::LocalSetup)?;
                        probe.accept_waveform(&[0.; 512]);
                        drop(probe);
                        super::cuda::report_placement();
                        eprintln!("\nCAELUM_PROVIDER_READY");
                    }
                    let decoder = sherpa(
                        &dir,
                        model,
                        &language,
                        threads,
                        &cfg.vocabulary,
                        if cuda { "cuda:cuda.conf" } else { "cpu" },
                    )
                    .map_err(|_| Failure::LocalSetup)?;
                    (
                        Recognizer::Sherpa {
                            decoder,
                            transducer: model.runtime == "sherpa-transducer",
                        },
                        if cuda { "cuda" } else { "cpu" }.into(),
                        if model.runtime == "sherpa-cohere" {
                            35
                        } else {
                            60
                        },
                    )
                }
            };
            Ok(Self {
                cfg: cfg.clone(),
                device,
                vad,
                recognizer,
                limit: limit * RATE,
                language,
            })
        }

        pub(super) fn decode(&mut self, pcm: &[i16], stop: &AtomicBool) -> Result<Transcript> {
            let samples: Vec<_> = pcm.iter().map(|s| *s as f32 / 32768.).collect();
            let parts = regions(&self.vad, &samples, stop)?;
            let mut texts = Vec::new();
            let mut languages = HashSet::new();
            let mut words = Vec::new();
            for (start, end) in super::windows(&parts, self.limit) {
                check(stop)?;
                let chunk = &samples[start..end];
                let mut t = match &mut self.recognizer {
                    Recognizer::Sherpa {
                        decoder: rec,
                        transducer,
                    } => {
                        let stream = rec.create_stream();
                        stream.accept_waveform(RATE as i32, chunk);
                        rec.decode(&stream);
                        let r = stream.get_result().ok_or(Failure::LocalDecode)?;
                        // Only the transducer adapter supplies token-level
                        // timing and repetition evidence in the source pipeline.
                        if *transducer && super::repeated(&r.tokens) {
                            return Err(Failure::LocalDecode);
                        }
                        let mut words: Vec<Word> = Vec::new();
                        if *transducer
                            && let Some(times) = r.timestamps
                            && times.len() == r.tokens.len()
                        {
                            let duration = chunk.len() as f64 / RATE as f64;
                            for (token, time) in r.tokens.iter().zip(times) {
                                if words.is_empty() || token.starts_with(['▁', ' ']) {
                                    let start = (time as f64).clamp(0., duration);
                                    words.push(Word {
                                        word: token.trim_start_matches(['▁', ' ']).into(),
                                        start,
                                        end: duration,
                                    });
                                } else if let Some(w) = words.last_mut() {
                                    w.word.push_str(token);
                                }
                            }
                            words.retain(|w| !w.word.is_empty());
                            let mut end = duration;
                            for word in words.iter_mut().rev() {
                                word.end = end;
                                end = word.start;
                            }
                        }
                        Transcript {
                            text: r.text,
                            words,
                            language: r.lang,
                            ..Default::default()
                        }
                    }
                    Recognizer::Miskal(engine) => Transcript {
                        text: engine.decode(chunk),
                        ..Default::default()
                    },
                    Recognizer::Cohere(session) => {
                        if chunk.len() < RATE / 50 {
                            continue;
                        }
                        let options = RunOptions {
                            language: (!self.language.is_empty()).then(|| self.language.clone()),
                            timestamps: TimestampKind::Word,
                            transcript_style: TranscriptStyle::Verbatim,
                            ..Default::default()
                        };
                        let r = session
                            .run(chunk, &options)
                            .map_err(|_| Failure::LocalDecode)?;
                        if super::repeated(&r.tokens.iter().map(|t| t.id).collect::<Vec<_>>()) {
                            return Err(Failure::LocalDecode);
                        }
                        let duration = chunk.len() as f64 / RATE as f64;
                        let words = r
                            .words
                            .into_iter()
                            .filter(|w| {
                                !w.text.trim().is_empty()
                                    && w.t0_ms >= 0
                                    && w.t1_ms >= w.t0_ms
                                    && (w.t0_ms as f64) < duration * 1000.
                            })
                            .map(|w| Word {
                                word: w.text.trim().to_owned(),
                                start: w.t0_ms as f64 / 1000.,
                                end: (w.t1_ms as f64 / 1000.).min(duration),
                            })
                            .collect();
                        Transcript {
                            text: r.text,
                            words,
                            language: r.language.unwrap_or_default(),
                            ..Default::default()
                        }
                    }
                    #[cfg(feature = "whisper")]
                    Recognizer::Whisper(whisper) => {
                        let result = whisper.decode(chunk, &self.language, stop);
                        check(stop)?;
                        let t = result.map_err(|_| Failure::LocalDecode)?;
                        self.device = whisper.device().into();
                        t
                    }
                };
                check(stop)?;
                if super::looping(&t.text, chunk.len()) {
                    return Err(Failure::LocalDecode);
                }
                if !t.language.is_empty() {
                    languages.insert(t.language);
                }
                let cleaned = super::filter(&t.text, &self.cfg.vocabulary);
                if !cleaned.is_empty() {
                    texts.push(cleaned);
                    let offset = start as f64 / RATE as f64;
                    for w in &mut t.words {
                        w.start += offset;
                        w.end += offset;
                    }
                    words.extend(t.words);
                }
            }
            let language = if !self.language.is_empty() {
                self.language.clone()
            } else if languages.len() > 1 {
                "mixed".into()
            } else {
                languages
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "auto".into())
            };
            Ok(Transcript {
                text: texts.join(" "),
                words,
                language,
                start: 0,
            })
        }
    }

    #[cfg(windows)]
    fn runtime(directory: Option<std::path::PathBuf>) -> anyhow::Result<()> {
        static LOADED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        load_libraries(
            &LOADED,
            directory.as_deref(),
            &["onnxruntime.dll", "sherpa-onnx-c-api.dll"],
        )
    }

    #[cfg(windows)]
    fn load_libraries(
        loaded: &std::sync::OnceLock<bool>,
        directory: Option<&Path>,
        files: &[&str],
    ) -> anyhow::Result<()> {
        use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
        use windows_sys::Win32::System::LibraryLoader::*;
        let ok = loaded.get_or_init(|| {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            let Some(mut root) = exe.parent() else {
                return false;
            };
            // Cargo runs tests under profile/deps or profile/build/.../out.
            if cfg!(test)
                && let Some(profile) = exe
                    .ancestors()
                    .find(|path| path.ends_with("debug") || path.ends_with("release"))
            {
                root = profile;
            }
            if let Some(dir) = directory {
                root = dir;
            }
            for file in files {
                let path = root.join(file);
                let absolute: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
                let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
                // Keep the handles for the process lifetime, including after
                // the idle decoder is evicted and rebuilt.
                if unsafe { LoadLibraryExW(absolute.as_ptr(), null_mut(), flags) }.is_null() {
                    return false;
                }
            }
            true
        });
        anyhow::ensure!(*ok, "Missing local speech runtime files.");
        Ok(())
    }
    fn detector_with(provider: &str) -> anyhow::Result<VoiceActivityDetector> {
        // Only the bundled, public VAD weights pass through this temporary file.
        let mut file = tempfile::Builder::new().suffix(".onnx").tempfile()?;
        file.write_all(include_bytes!("../assets/data/silero_vad.onnx"))?;
        file.flush()?;
        // ONNX Runtime opens the model independently. Release our write
        // handle first since the Windows loader denies shared writes.
        let path = file.into_temp_path();
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(path.to_string_lossy().into_owned()),
                threshold: 0.5,
                min_silence_duration: 0.3,
                min_speech_duration: 0.1,
                window_size: 512,
                max_speech_duration: 60.,
            },
            sample_rate: RATE as i32,
            num_threads: 1,
            provider: Some(provider.into()),
            ..Default::default()
        };
        VoiceActivityDetector::create(&config, 90.)
            .ok_or_else(|| anyhow::anyhow!("Unable to load Silero."))
    }
    fn regions(
        vad: &VoiceActivityDetector,
        samples: &[f32],
        stop: &AtomicBool,
    ) -> Result<Vec<(usize, usize)>> {
        vad.reset();
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut drain = || {
            while !vad.is_empty() {
                let Some(segment) = vad.front() else { break };
                let start = segment.start().max(0) as usize;
                let begin = start.saturating_sub(2400);
                let end = (start + segment.samples().len() + 2400).min(samples.len());
                if end > begin {
                    if let Some(prev) = out.last_mut()
                        && begin <= prev.1
                    {
                        prev.1 = prev.1.max(end);
                    } else {
                        out.push((begin, end));
                    }
                }
                vad.pop();
            }
        };
        for window in samples.chunks(512) {
            check(stop)?;
            if window.len() == 512 {
                vad.accept_waveform(window);
            } else {
                let mut last = [0.; 512];
                last[..window.len()].copy_from_slice(window);
                vad.accept_waveform(&last);
            }
            drain();
        }
        vad.flush();
        drain();
        Ok(out)
    }

    fn sherpa(
        dir: &Path,
        model: &Model,
        language: &str,
        threads: i32,
        vocabulary: &str,
        device: &str,
    ) -> anyhow::Result<OfflineRecognizer> {
        let file = |role: &str| -> anyhow::Result<Option<String>> {
            Ok(Some(model.file(dir, role)?.to_string_lossy().into_owned()))
        };
        let mut r = OfflineRecognizerConfig {
            decoding_method: Some("greedy_search".into()),
            ..Default::default()
        };
        let cfg = &mut r.model_config;
        cfg.num_threads = threads;
        cfg.provider = Some(device.into());
        cfg.tokens = file("tokens")?;
        let lang = if language.is_empty() { "en" } else { language }.to_owned();
        let mut hints = None;
        match model.runtime.as_str() {
            "sherpa-transducer" => {
                cfg.transducer.encoder = file("encoder")?;
                cfg.transducer.decoder = file("decoder")?;
                cfg.transducer.joiner = file("joiner")?;
                cfg.model_type = Some("nemo_transducer".into());
                if !vocabulary.is_empty() {
                    let tokens = std::fs::read_to_string(model.file(dir, "tokens")?)?;
                    let pieces = tokens
                        .lines()
                        .filter_map(|l| l.rsplit_once(' ').map(|(s, _)| s))
                        .collect::<Vec<_>>();
                    let chars: HashSet<_> = pieces
                        .iter()
                        .filter(|s| s.chars().count() == 1)
                        .flat_map(|s| s.chars())
                        .collect();
                    let phrases = super::phrases(vocabulary)
                        .into_iter()
                        .filter(|s| {
                            s.chars()
                                .all(|ch| ch.is_whitespace() || chars.contains(&ch))
                        })
                        .collect::<Vec<_>>();
                    if !phrases.is_empty() {
                        let temp = tempfile::tempdir()?;
                        let bpe = temp.path().join("vocab");
                        let words = temp.path().join("words");
                        std::fs::write(
                            &bpe,
                            pieces
                                .iter()
                                .filter(|s| !s.is_empty())
                                .map(|s| format!("{s}\t-1"))
                                .collect::<Vec<_>>()
                                .join("\n"),
                        )?;
                        std::fs::write(&words, phrases.join("\n"))?;
                        cfg.modeling_unit = Some("bpe".into());
                        cfg.bpe_vocab = Some(bpe.to_string_lossy().into_owned());
                        r.hotwords_file = Some(words.to_string_lossy().into_owned());
                        r.hotwords_score = 1.5;
                        r.decoding_method = Some("modified_beam_search".into());
                        hints = Some(temp);
                    }
                }
            }
            "sherpa-cohere" => {
                let c = &mut cfg.cohere_transcribe;
                c.encoder = file("encoder")?;
                c.decoder = file("decoder")?;
                c.language = Some(lang);
                c.use_itn = true;
                c.use_punct = true;
            }
            "sherpa-canary" => {
                let c = &mut cfg.canary;
                c.encoder = file("encoder")?;
                c.decoder = file("decoder")?;
                c.src_lang = Some(lang.clone());
                c.tgt_lang = Some(lang);
                c.use_pnc = true;
            }
            "sherpa-moonshine" => {
                let c = &mut cfg.moonshine;
                c.encoder = file("encoder")?;
                c.preprocessor = file("preprocessor")?;
                c.uncached_decoder = file("uncached_decoder")?;
                c.cached_decoder = file("cached_decoder")?;
            }
            _ => anyhow::bail!("Unsupported model."),
        }
        let decoder = OfflineRecognizer::create(&r)
            .ok_or_else(|| anyhow::anyhow!("Failed to load recognizer."));
        drop(hints);
        decoder
    }
    #[test]
    fn bundled_detector_rejects_silence() {
        #[cfg(windows)]
        runtime(None).unwrap();
        let vad = detector_with("cpu").unwrap();
        assert!(
            regions(&vad, &vec![0.; RATE], &AtomicBool::new(false))
                .unwrap()
                .is_empty()
        );
    }
}

#[cfg(any(feature = "local", test))]
fn windows(regions: &[(usize, usize)], limit: usize) -> Vec<(usize, usize)> {
    let Some((&(mut begin, mut end), rest)) = regions.split_first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut emit = |mut start: usize, stop: usize| {
        while start < stop {
            let next = (start + limit).min(stop);
            out.push((start, next));
            start = next;
        }
    };
    // Decide whether to bridge the pause using the whole preceding speech
    // span. A hard split must not make its short remainder eligible again.
    for &(following, stop) in rest {
        if stop - begin <= limit && (end - begin) * 100 < limit * 45 {
            end = stop;
        } else {
            emit(begin, end);
            (begin, end) = (following, stop);
        }
    }
    emit(begin, end);
    out
}
#[cfg(any(feature = "local", test))]
fn repeated<T: std::hash::Hash + Eq>(tokens: &[T]) -> bool {
    let mut seen = std::collections::HashMap::new();
    tokens.windows(4).any(|group| {
        let n = seen.entry(group).or_insert(0);
        *n += 1;
        *n > 4
    })
}
#[cfg(any(feature = "local", test))]
pub(crate) fn looping(text: &str, samples: usize) -> bool {
    let words = crate::quality::words(text);
    words.len() * crate::audio::RATE > 12 * samples.max(crate::audio::RATE) || repeated(&words)
}
#[cfg(any(feature = "local", test))]
fn phrases(vocabulary: &str) -> Vec<String> {
    static SEPARATOR: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"[^\p{L}\p{N}_]+").unwrap());
    let bounded = vocabulary.chars().take(4000).collect::<String>();
    let mut phrases = Vec::new();
    for part in bounded.split([',', '\n']) {
        let phrase = SEPARATOR
            .replace_all(part, " ")
            .trim()
            .chars()
            .take(128)
            .collect::<String>();
        if !phrase.is_empty() && !phrases.contains(&phrase) {
            phrases.push(phrase);
        }
        if phrases.len() >= 128 {
            break;
        }
    }
    phrases
}
#[cfg(any(feature = "local", test))]
fn filter(text: &str, vocabulary: &str) -> String {
    static SPEECH: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"[\p{L}\p{N}]").unwrap());
    let text = text.trim();
    if !SPEECH.is_match(text) {
        return String::new();
    }
    let canonical = |value: &str| crate::quality::words(value).join(" ");
    // Only vocabulary terms are deduplicated and length limited. The whole
    // transcript (including repeated words) must take part in this decision.
    let normalized = canonical(text);
    if matches!(
        crate::quality::fold(text).as_str(),
        "[music]" | "(music)" | "[applause]" | "(applause)"
    ) || matches!(
        normalized.as_str(),
        "subtitles by the amara org community" | "subtitles by amara org"
    ) {
        return String::new();
    }
    let terms = phrases(vocabulary);
    if terms.len() >= 2 {
        let prompt = terms
            .iter()
            .map(|term| canonical(term))
            .collect::<Vec<_>>()
            .join(" ");
        if normalized == prompt {
            return String::new();
        }
        // Require distinct prompt words first. The permissive separators
        // below must never turn e.g. “blue, print” into a match for “blueprint”.
        if normalized
            .strip_prefix(&prompt)
            .is_some_and(|tail| tail.starts_with(' '))
        {
            let prefix = prompt
                .split_whitespace()
                .map(crate::quality::insensitive_literal)
                .collect::<Vec<_>>()
                .join(r"[^\p{L}\p{N}]*");
            if let Ok(pattern) = regex::Regex::new(&format!(r"(?i)^\s*{prefix}[^\p{{L}}\p{{N}}]*"))
            {
                return pattern.replace(text, "").trim().to_owned();
            }
        }
    }
    text.into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "local")]
    #[test]
    fn enforce_model_memory_limits_without_guessing_unknown_available_ram() {
        for model in crate::models::catalog() {
            let total = model.min_mem_total_mb;
            let available = model.min_ram_available_mb;
            assert_eq!(check_memory(model, (total, available)), Ok(()));
            assert_eq!(check_memory(model, (total, 0)), Ok(()));
            if total > 0 {
                assert_eq!(
                    check_memory(model, (total - 1, available)),
                    Err(Failure::NoMemory)
                );
            }
            if available > 1 {
                assert_eq!(
                    check_memory(model, (total, available - 1)),
                    Err(Failure::NoMemory)
                );
            }
        }
    }

    #[test]
    fn warming_survives_the_idle_timer_only_until_release_or_cancel() {
        let stop = Arc::new(AtomicBool::new(false));
        let other = Arc::new(AtomicBool::new(false));
        let mut prepared = Preparation {
            recording: Arc::downgrade(&stop),
            failure: None,
        };
        assert!(prepared.active());
        prepared.consume(&Arc::downgrade(&other)).unwrap();
        assert!(prepared.active());
        prepared.consume(&Arc::downgrade(&stop)).unwrap();
        assert!(!prepared.active());
        prepared.recording = Arc::downgrade(&stop);
        stop.store(true, std::sync::atomic::Ordering::Release);
        assert!(!prepared.active());
        prepared.recording = Arc::downgrade(&other);
        drop(other);
        assert!(!prepared.active());
    }

    #[test]
    fn timed_out_reply_releases_a_late_warm_up_before_retry() {
        for failure in [None, Some(Failure::NoMemory)] {
            let owner = Arc::new(AtomicBool::new(false));
            let recording = Arc::downgrade(&owner);
            let (tx, _rx) = mpsc::channel();
            let reply = Completion::Reply {
                recording: recording.clone(),
                tx,
            };
            let mut prepared = Preparation { recording, failure };
            assert_eq!(
                prepared.begin(&reply, &AtomicBool::new(true)),
                Err(Failure::Cancelled)
            );
            assert!(!prepared.active());
            assert_eq!(prepared.begin(&reply, &AtomicBool::new(false)), Ok(()));
            assert_eq!(Arc::strong_count(&owner), 1);
        }
    }

    #[test]
    fn transient_memory_pressure_during_warmup_allows_load_at_release() {
        let stop = Arc::new(AtomicBool::new(false));
        let mut prepared = Preparation {
            recording: Arc::downgrade(&stop),
            failure: Some(Failure::NoMemory),
        };
        assert_eq!(prepared.consume(&Arc::downgrade(&stop)), Ok(()));
        assert!(prepared.failure.is_none());
    }

    #[test]
    fn failed_preparation_belongs_to_one_recording_and_never_to_a_retry() {
        let stop = Arc::new(AtomicBool::new(false));
        let other = Arc::new(AtomicBool::new(false));
        let mut failed = Preparation {
            recording: Arc::downgrade(&stop),
            failure: Some(Failure::LocalSetup),
        };
        assert!(!failed.active());
        assert_eq!(failed.consume(&Arc::downgrade(&other)), Ok(()));
        assert_eq!(
            failed.consume(&Arc::downgrade(&stop)),
            Err(Failure::LocalSetup)
        );
        assert_eq!(failed.consume(&Arc::downgrade(&stop)), Ok(()));
    }

    #[test]
    fn model_state_wakes_the_ui_on_release_but_not_on_every_decode() {
        let (changed, changes) = async_channel::bounded(1);
        let status = Residency {
            current: Mutex::default(),
            changed,
        };
        status.release();
        assert!(changes.is_empty());
        let mut loaded = Loaded {
            id: "active".into(),
            device: "cpu".into(),
            ..Loaded::default()
        };
        status.publish(loaded.clone());
        assert_eq!(changes.try_recv(), Ok(()));
        loaded.decode_ms = 200.;
        status.publish(loaded.clone());
        assert!(changes.is_empty());
        status.release();
        assert!(
            matches!(&*status.current.lock().unwrap(), ModelState::Released(id) if id == "active")
        );
        assert_eq!(changes.try_recv(), Ok(()));
        status.publish(loaded);
        assert_eq!(changes.try_recv(), Ok(()));
        let mut cfg = Speech {
            local_idle_seconds: 1,
            ..Speech::default()
        };
        assert_eq!(idle_timeout(&cfg), Some(Duration::from_secs(1)));
        cfg.local_idle_seconds = 0;
        assert_eq!(idle_timeout(&cfg), None);
    }

    #[test]
    fn offline_gate_checks_rms_over_the_entire_recording() {
        let audible = |samples: Vec<i16>, silence_dbfs| {
            Clip {
                samples: Arc::new(samples),
                silence_dbfs,
            }
            .audible()
        };
        let boundary = 20. * (1024.0_f64 / 32768.).log10();
        assert!(!audible(vec![], -60.));
        assert!(!audible(vec![0; 16_000], -90.));
        assert!(!audible(vec![1023; 16_000], boundary));
        assert!(!audible(vec![-1024; 16_000], boundary));
        assert!(audible(vec![1025; 16_000], boundary));
        assert!(audible(vec![i16::MIN; 16_000], -30.));
        let mut peaked = vec![0; 16_000 * 3];
        peaked[..3200].fill(2048);
        assert!(!audible(peaked.clone(), -30.));
        assert!(audible(peaked, -40.));
    }

    #[test]
    fn split_after_pause_decision_preserves_origins_and_ends() {
        for limit in [30, 35, 60] {
            assert_eq!(
                windows(&[(0, limit + 2), (limit + 4, limit + 5)], limit),
                [(0, limit), (limit, limit + 2), (limit + 4, limit + 5)]
            );
            assert_eq!(
                windows(&[(1, 1 + limit * 2), (5 + limit * 2, 8 + limit * 2)], limit),
                [
                    (1, 1 + limit),
                    (1 + limit, 1 + 2 * limit),
                    (5 + 2 * limit, 8 + 2 * limit)
                ]
            );
        }
        assert_eq!(windows(&[(0, 45), (50, 51)], 100), [(0, 45), (50, 51)]);
        assert_eq!(windows(&[(0, 44), (50, 51)], 100), [(0, 51)]);
        assert!(windows(&[], 30).is_empty());
    }

    #[test]
    fn repetition_checks_include_model_tokens_before_decoding_words() {
        assert!(!repeated(&[1u32, 2, 3, 4].repeat(4)));
        assert!(repeated(&[1u32, 2, 3, 4].repeat(5)));
        assert!(repeated(&["a", "b", "c", "d"].repeat(5)));
        assert!(!looping("one two three four", 8_000));
    }

    #[test]
    fn only_remove_a_complete_multiword_prompt() {
        for (vocabulary, spoken) in [
            ("blue, print", "Blueprint approved."),
            ("GP, UI", "GPUI"),
            ("meet, ing", "Meeting moved to Tuesday."),
            ("blue, print", "Blue printer ready."),
            ("blue, print", "blue_print ready."),
            ("blue, print", "Blue, blue, print."),
            ("blue, print", "Blue-printed yesterday."),
            ("Blue", "Blue"),
            ("One,One", "One"),
        ] {
            assert_eq!(filter(spoken, vocabulary), spoken);
        }
        assert_eq!(filter("BLUE, PRINT.", "blue, print"), "");
        assert_eq!(filter("Straße, Bogotá!", "STRASSE, Bogotá"), "");
        assert_eq!(filter("GP, UI. GPUI is ready.", "GP, UI"), "GPUI is ready.");
        assert_eq!(filter("one, two, two", "one, two"), "two");
        let tail = "word ".repeat(80);
        assert_eq!(filter(&format!("one two {tail}"), "one, two"), tail.trim());
        assert_eq!(
            phrases(&format!("{}abc", "ø".repeat(4000))),
            ["ø".repeat(128)]
        );
        assert_eq!(filter("___ …!", "___"), "");
        assert_eq!(filter("\u{0345}", ""), "");
        assert_eq!(
            filter("İstanbul İzmir sent today.", "İstanbul, İzmir"),
            "sent today."
        );
    }

    #[test]
    fn speech_chunks_respect_pauses_and_limits() {
        assert_eq!(
            windows(&[(5, 20), (40, 72), (88, 340)], 100),
            [(5, 72), (88, 188), (188, 288), (288, 340)]
        );
        assert!(looping(&"test ".repeat(10), 16000));
        assert!(!looping("a short dictation", 16000));
        assert_eq!(filter("One, two. Some text", "one, two"), "Some text");
        assert_eq!(filter("One", "one"), "One");
        assert_eq!(filter("[Music]", ""), "");
    }
}
