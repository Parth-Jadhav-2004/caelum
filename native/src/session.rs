//! All changes to the recording state pass through one mailbox. The CPAL
//! stream and the original destination live on this thread. Recognition can
//! finish out of order, but a stale worker cannot insert or save text.
use crate::{
    audio::{Capture, Level},
    chunks::Chunks,
    config::Config,
    history::{Entry, History},
    online::Failure,
    profile::Profile,
    speech::Engine,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(PartialEq, Eq)]
pub enum Delivery {
    Inserted,
    // Only a focus mismatch before dispatch may be retried.
    AwaitFocus,
    Failed,
}
impl Delivery {
    pub fn dispatched(ok: bool) -> Self {
        if ok { Self::Inserted } else { Self::Failed }
    }
}
pub trait Destination {
    fn insert(&mut self, text: &str) -> Delivery;
}
pub trait Desktop {
    fn locked(&self) -> bool;
    fn select(&self, backend: &str, address: Option<&str>) -> Option<Box<dyn Destination>>;
    /// Dropping this guard resumes only media paused by this session.
    fn pause_media(&self) -> Option<Box<dyn Media>>;
}
pub trait Media {}
// Both desktop adapters wait for the recording to drop the last sender before resuming media.
impl Media for mpsc::Sender<()> {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Dictation,
    Microphone,
    Practice,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    Listening,
    Processing,
    Refining,
    WaitingForFocus,
    Retry,
    Paused,
    Stopped,
}
impl Phase {
    pub fn busy(self) -> bool {
        matches!(
            self,
            Self::Starting
                | Self::Listening
                | Self::Processing
                | Self::Refining
                | Self::WaitingForFocus
        )
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Ready",
            Self::Starting => "Starting",
            Self::Listening => "Listening",
            Self::Processing => "Transcribing",
            Self::Refining => "Refining",
            Self::WaitingForFocus => "Waiting for original field",
            Self::Retry => "Recording held for retry",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
        }
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    Start,
    StartToken(u64, Option<String>),
    StopToken(u64),
    CancelToken(u64),
    Toggle,
    Finish,
    Cancel,
    Retry,
    Pause,
    Resume,
    StopService,
    StartService,
    Lock,
    TestMicrophone,
    Practice { allow_upload: bool },
    ArmPractice(Option<bool>),
    Configure { cfg: Arc<Config>, enabled: bool },
    TestShortcut(bool),
    Press,
    PressAt(String),
    AlternatePress(Option<String>),
    Release,
    Open,
    Settings,
    Reload,
    Quit,
}

/// Keep capture, consent and decoder failures typed all the way to the
/// UI. Status consumers never need to inspect text from an error string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NoSpeech,
    Microphone,
    Disconnect,
    Interrupted,
    Expired,
    Consent,
    Recognition(Failure),
}
impl Problem {
    pub fn message(self) -> String {
        match self {
            Self::NoSpeech => "No speech detected. Try recording again.",
            Self::Microphone => {
                "Microphone unavailable. Choose a microphone and check input permissions."
            }
            Self::Disconnect => "Microphone disconnected. Recording discarded.",
            Self::Interrupted => "Capture interrupted. Recording discarded.",
            Self::Expired => "Retry window expired. Pending audio discarded.",
            Self::Consent => "Confirm that this practice recording can go to your provider.",
            Self::Recognition(failure) => return failure.to_string(),
        }
        .into()
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Notice {
    pub kind: Kind,
    pub problem: Problem,
}
pub enum Event {
    Phase(Phase, Kind),
    Meter(Level),
    Notice(Notice),
    RetryProblem(Failure),
    MicrophoneOk,
    PracticeResult(String),
    Done {
        entry: Box<Entry>,
        dispatch_ms: f64,
        fallback: bool,
        storage_error: bool,
    },
    Forget,
    ShortcutStatus(Result<(), String>),
    ShortcutLabel(String),
    Tray(bool),
    Open,
    Settings,
    Reload,
    Quit,
}
type Response = Result<Entry, Failure>;
enum Mail {
    Action(Action),
    ReserveInstaller(Sender<Option<Arc<()>>>),
    Refining(u64),
    Finished(u64, Box<Response>),
}

#[derive(Clone)]
pub struct Control {
    tx: Sender<Mail>,
}
impl Control {
    /// Ask the capture thread itself. A stale idle phase in a rendered frame
    /// is not sufficient permission to exit while audio is in flight.
    pub fn reserve_installer(&self) -> anyhow::Result<Arc<()>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(Mail::ReserveInstaller(tx));
        rx.recv_timeout(Duration::from_secs(3))
            .ok()
            .flatten()
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Finish dictation or discard the pending recording before installing."
                )
            })
    }
    pub fn send(&self, action: Action) {
        let _ = self.tx.send(Mail::Action(action));
    }
}
pub type Events = async_channel::Receiver<Event>;
pub type Inbox = async_channel::Sender<Event>;

pub fn spawn(
    profile: Profile,
    cfg: Arc<Config>,
    engine: Engine,
    enabled: bool,
    desktop: impl FnOnce() -> Box<dyn Desktop> + Send + 'static,
) -> (Control, Inbox, Events) {
    let (tx, rx) = mpsc::channel();
    let (events, output) = async_channel::unbounded();
    let control = Control { tx };
    let address = control.clone();
    let ui = events.clone();
    thread::Builder::new()
        .name("caelum-capture".into())
        .spawn(move || {
            let mut session = Session {
                profile,
                cfg,
                engine,
                enabled,
                desktop: desktop(),
                control: address,
                ui,
                installer: Default::default(),
                sample_return: None,
                phase: Phase::Idle,
                kind: Kind::Dictation,
                shortcut_test: false,
                practice_consent: None,
                held: false,
                gestures: Gestures::default(),
                generation: 0,
                task: None,
            };
            session.listen(rx);
        })
        .expect("Could not start recording worker");
    (control, events, output)
}

struct Recording {
    cfg: Arc<Config>,
    target: Option<Box<dyn Destination>>,
    capture: Option<Capture>,
    media: Option<Box<dyn Media>>,
    chunks: Option<Chunks>,
    preparing: bool,
    missing_model: bool,
    pending: Option<(Entry, Instant)>,
    pcm: Option<Arc<Vec<i16>>>,
    stop: Arc<AtomicBool>,
    expires: Option<Instant>,
    released: Instant,
}
impl Recording {
    fn should_prepare(&self, kind: Kind, level: Level) -> bool {
        !self.preparing
            && kind == Kind::Dictation
            // Only prepare strictly local recordings. Decisions about
            // fallback providers must be made on the completed recording.
            && self.cfg.stt.engine == "local"
            && self.cfg.stt.fallback == "none"
            && !self.cfg.stt.local_model.is_empty()
            && !level.full
            && level.duration_ms() >= self.cfg.app.minimum_recording_ms as usize
            && level.audible()
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.chunks.take();
        self.capture.take();
        self.media.take();
    }
}

// Desktop bindings can launch one control process per key edge. A stop
// may arrive before its start, or after a newer gesture has begun. Keep
// only bounded, opaque token IDs and never re-arm a completed gesture.
#[derive(Default)]
struct Gestures {
    current: Option<u64>,
    seen: VecDeque<u64>,
}
impl Gestures {
    fn remember(&mut self, token: u64) -> bool {
        if self.seen.contains(&token) || self.current == Some(token) {
            return false;
        }
        if self.seen.len() >= 1024 {
            self.seen.pop_front();
        }
        self.seen.push_back(token);
        true
    }
}

struct Session {
    profile: Profile,
    cfg: Arc<Config>,
    engine: Engine,
    enabled: bool,
    desktop: Box<dyn Desktop>,
    control: Control,
    ui: Inbox,
    installer: std::sync::Weak<()>,
    sample_return: Option<Phase>,
    phase: Phase,
    kind: Kind,
    shortcut_test: bool,
    practice_consent: Option<bool>,
    held: bool,
    gestures: Gestures,
    generation: u64,
    task: Option<Recording>,
}
impl Session {
    fn emit(&self, event: Event) {
        let _ = self.ui.try_send(event);
    }
    fn status(&mut self, phase: Phase) {
        self.phase = phase;
        self.emit(Event::Phase(phase, self.kind));
    }
    fn clear(&mut self) {
        // A live recording always finishes with the settings captured at
        // press. Apply a later model or device change only after it ends.
        if self
            .task
            .take()
            .is_some_and(|task| task.cfg.stt != self.cfg.stt)
        {
            self.engine.local.configure(&self.cfg.stt);
        }
        self.held = false;
        self.gestures.current = None;
        self.generation = self.generation.wrapping_add(1);
        self.kind = Kind::Dictation;
        if let Some(previous) = self.sample_return.take() {
            self.status(previous);
        } else if !matches!(self.phase, Phase::Paused | Phase::Stopped) {
            self.status(Phase::Idle);
        }
    }
    fn dismiss(&mut self) {
        self.clear();
        self.emit(Event::Forget);
    }
    fn abort(&mut self, problem: Problem) {
        let kind = self.kind;
        self.clear();
        self.emit(Event::Notice(Notice { kind, problem }));
    }
    fn listen(&mut self, rx: Receiver<Mail>) {
        loop {
            let timeout = match self.phase {
                Phase::WaitingForFocus => Some(Duration::from_millis(200)),
                Phase::Listening => Some(Duration::from_millis(33)),
                Phase::Retry => self
                    .task
                    .as_ref()
                    .and_then(|t| t.expires)
                    .map(|d| d.saturating_duration_since(Instant::now())),
                _ => None,
            };
            let command = if let Some(delay) = timeout {
                match rx.recv_timeout(delay) {
                    Ok(message) => message,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        self.poll();
                        continue;
                    }
                    Err(_) => return,
                }
            } else if let Ok(message) = rx.recv() {
                message
            } else {
                return;
            };
            match command {
                Mail::ReserveInstaller(answer) => {
                    let _ = answer.send(self.reserve_installer());
                }
                Mail::Action(Action::Quit) => {
                    self.dismiss();
                    self.emit(Event::Quit);
                    return;
                }
                Mail::Action(action) => self.act(action),
                Mail::Refining(id) if id == self.generation && self.phase == Phase::Processing => {
                    self.status(Phase::Refining)
                }
                Mail::Finished(id, result)
                    if id == self.generation
                        && matches!(self.phase, Phase::Processing | Phase::Refining) =>
                {
                    self.finish(*result)
                }
                _ => {}
            }
        }
    }
    fn reserve_installer(&mut self) -> Option<Arc<()>> {
        if self.task.is_some()
            || self.phase.busy()
            || self.phase == Phase::Retry
            || self.installer.strong_count() > 0
        {
            return None;
        }
        let ticket = Arc::new(());
        self.installer = Arc::downgrade(&ticket);
        Some(ticket)
    }
    fn act(&mut self, action: Action) {
        use Action::*;
        match action {
            Configure { cfg, enabled } => {
                if !self.phase.busy() && self.cfg.stt != cfg.stt {
                    self.engine.local.configure(&cfg.stt);
                }
                // Only a missing local model permits repairing the decoder
                // choice for retained audio. Never change where it can be sent.
                if self.phase == Phase::Retry
                    && let Some(task) = &mut self.task
                    && task.missing_model
                    && task.cfg.stt.engine == "local"
                    && cfg.stt.engine == "local"
                    && !cfg.stt.local_model.is_empty()
                {
                    Arc::make_mut(&mut task.cfg)
                        .stt
                        .local_model
                        .clone_from(&cfg.stt.local_model);
                }
                self.cfg = cfg;
                self.enabled = enabled;
                if !enabled && self.kind == Kind::Dictation && self.task.is_some() {
                    self.dismiss();
                }
            }
            ArmPractice(consent) => {
                self.practice_consent = consent;
                if consent.is_none() && self.kind == Kind::Practice && self.phase.busy() {
                    self.dismiss();
                }
            }
            TestShortcut(value) => self.shortcut_test = value,
            StartToken(token, address)
                if self.enabled && !matches!(self.phase, Phase::Paused | Phase::Stopped) =>
            {
                if self.gestures.remember(token) && matches!(self.phase, Phase::Idle | Phase::Retry)
                {
                    self.begin_at(Kind::Dictation, false, address.as_deref());
                    if self.phase == Phase::Listening {
                        self.gestures.current = Some(token);
                    }
                }
            }
            StopToken(token) | CancelToken(token) => {
                self.gestures.remember(token);
                if self.gestures.current == Some(token) {
                    if matches!(action, CancelToken(_)) {
                        self.dismiss();
                    } else {
                        self.release();
                    }
                }
            }
            Press | PressAt(_) | AlternatePress(_) if self.shortcut_test => {}
            Press | PressAt(_) | AlternatePress(_)
                if !self.enabled && self.practice_consent.is_some() =>
            {
                let toggle = (self.cfg.app.recording_mode == "toggle")
                    != matches!(action, AlternatePress(_));
                if toggle && self.phase == Phase::Listening && self.kind == Kind::Practice {
                    self.release();
                } else if self.phase == Phase::Idle {
                    self.begin(Kind::Practice, self.practice_consent == Some(true));
                    self.held = !toggle && self.phase == Phase::Listening;
                }
            }
            Press | PressAt(_) | AlternatePress(_) if self.enabled => {
                let toggle = (self.cfg.app.recording_mode == "toggle")
                    != matches!(action, AlternatePress(_));
                if self.phase == Phase::Listening && self.kind == Kind::Dictation {
                    if toggle {
                        self.release();
                    } else if self.gestures.current.is_none() {
                        // A tray start has no matching press. Let a subsequent
                        // hold and release finish it, preserving token ownership.
                        self.held = true;
                    }
                } else if matches!(self.phase, Phase::Idle | Phase::Retry) {
                    let address = match &action {
                        PressAt(address) | AlternatePress(Some(address)) => Some(address.as_str()),
                        _ => None,
                    };
                    self.begin_at(Kind::Dictation, false, address);
                    self.held = !toggle && self.phase == Phase::Listening;
                }
            }
            Release if self.held => {
                self.held = false;
                self.release();
            }
            Toggle
                if self.enabled
                    && self.phase == Phase::Listening
                    && self.kind == Kind::Dictation =>
            {
                self.release()
            }
            Toggle | Start if self.enabled => self.begin(Kind::Dictation, false),
            Finish => self.release(),
            Cancel if self.kind == Kind::Microphone => self.clear(),
            Cancel | Lock => self.dismiss(),
            Retry if self.phase == Phase::Retry => {
                if self.expired() {
                    return;
                }
                if self.desktop.locked() {
                    self.dismiss();
                    return;
                }
                self.recognize();
            }
            Pause if self.phase != Phase::Stopped => {
                self.dismiss();
                self.status(Phase::Paused);
            }
            StopService => {
                self.dismiss();
                self.engine.local.unload();
                self.status(Phase::Stopped);
            }
            StartService if self.phase == Phase::Stopped => self.status(Phase::Idle),
            Resume if self.phase == Phase::Paused => self.status(Phase::Idle),
            TestMicrophone => self.begin(Kind::Microphone, false),
            Practice { allow_upload } => self.begin(Kind::Practice, allow_upload),
            Open => self.emit(Event::Open),
            Settings => self.emit(Event::Settings),
            Reload => self.emit(Event::Reload),
            _ => {}
        }
    }
    fn begin(&mut self, kind: Kind, allow_upload: bool) {
        self.begin_at(kind, allow_upload, None);
    }
    fn begin_at(&mut self, kind: Kind, allow_upload: bool, address: Option<&str>) {
        if self.installer.strong_count() > 0 || self.desktop.locked() {
            return;
        }
        // A fresh dictation may replace a retry, but only once input opens.
        // Retry itself always uses the original recording and its routing.
        let replacing = kind == Kind::Dictation && self.phase == Phase::Retry;
        // Testing the selected microphone is independent of the service.
        // Restore the exact prior state on completion, failure or cancellation.
        if kind == Kind::Microphone && matches!(self.phase, Phase::Paused | Phase::Stopped) {
            self.sample_return = Some(self.phase);
        } else if self.phase != Phase::Idle && !replacing {
            return;
        }
        let mut cfg = self.cfg.clone();
        if kind == Kind::Practice {
            if cfg.stt.engine == "online" && !allow_upload {
                self.emit(Event::Notice(Notice {
                    kind,
                    problem: Problem::Consent,
                }));
                return;
            }
            // An offline practice recording can never go to a fallback endpoint.
            Arc::make_mut(&mut cfg).stt.fallback = "none".into();
        }
        self.kind = kind;
        if !replacing {
            if kind != Kind::Microphone {
                self.emit(Event::Forget);
            }
            self.status(Phase::Starting);
        }
        let live = kind == Kind::Dictation && self.profile.input_wav.is_none();
        let target = if live {
            self.desktop.select(&cfg.app.backend, address)
        } else {
            None
        };
        let media = if live {
            self.desktop.pause_media()
        } else {
            None
        };
        let limit = match kind {
            Kind::Dictation => cfg.app.max_recording_seconds,
            Kind::Practice => 15,
            Kind::Microphone => 5,
        };
        let capture = if let Some(path) = &self.profile.input_wav {
            Capture::replay(path, &cfg.app, limit)
        } else {
            Capture::start(&cfg.app, limit)
        };
        let Ok(capture) = capture else {
            if replacing {
                self.emit(Event::Notice(Notice {
                    kind,
                    problem: Problem::Microphone,
                }));
            } else {
                self.abort(Problem::Microphone);
            }
            return;
        };
        if replacing {
            self.task = None;
            self.gestures.current = None;
            self.emit(Event::Forget);
            self.status(Phase::Starting);
        }
        let chunks = if kind == Kind::Dictation {
            self.engine.chunks(&cfg)
        } else {
            None
        };
        self.task = Some(Recording {
            cfg,
            target,
            capture: Some(capture),
            media,
            chunks,
            preparing: false,
            missing_model: false,
            pending: None,
            pcm: None,
            stop: Arc::new(AtomicBool::new(false)),
            expires: None,
            released: Instant::now(),
        });
        self.status(Phase::Listening);
    }
    fn expired(&mut self) -> bool {
        let expired = self
            .task
            .as_ref()
            .and_then(|t| t.expires)
            .is_some_and(|t| Instant::now() >= t);
        if expired {
            self.abort(Problem::Expired);
        }
        expired
    }
    fn poll(&mut self) {
        if self.phase == Phase::WaitingForFocus {
            if self.desktop.locked() {
                self.dismiss();
            } else {
                self.deliver();
            }
            return;
        }
        if self.phase == Phase::Retry {
            self.expired();
            return;
        }
        let Some(task) = &mut self.task else { return };
        let Some(mic) = task.capture.as_ref() else {
            return;
        };
        let Ok(level) = mic.level() else {
            self.abort(Problem::Disconnect);
            return;
        };
        if let Some(chunks) = &mut task.chunks {
            chunks.feed(level, |start, end| mic.chunk(start, end));
        }
        if task.should_prepare(self.kind, level) {
            task.preparing = true;
            self.engine.local.begin_recording(&task.cfg.stt, &task.stop);
        }
        self.emit(Event::Meter(level));
        if level.full {
            self.release();
        }
    }
    fn release(&mut self) {
        if self.phase != Phase::Listening {
            return;
        }
        self.held = false;
        self.status(Phase::Processing);
        let Some(task) = &mut self.task else { return };
        task.released = Instant::now();
        let result = task.capture.take().unwrap().finish();
        task.media.take();
        let Ok((pcm, level)) = result else {
            self.abort(Problem::Interrupted);
            return;
        };
        if self.desktop.locked() {
            self.dismiss();
            return;
        }
        if (self.kind == Kind::Dictation
            && level.duration_ms() < task.cfg.app.minimum_recording_ms as usize)
            || !level.audible()
        {
            self.abort(Problem::NoSpeech);
            return;
        }
        if self.kind == Kind::Microphone {
            self.clear();
            self.emit(Event::MicrophoneOk);
            return;
        }
        task.pcm = Some(Arc::new(pcm));
        self.recognize();
    }
    fn recognize(&mut self) {
        self.status(Phase::Processing);
        self.generation = self.generation.wrapping_add(1);
        let Some(task) = &mut self.task else { return };
        let Some(pcm) = task.pcm.clone() else { return };
        // Keep timing from the original release, including stream shutdown and any retry.
        let (stop, chunks, cfg) = (task.stop.clone(), task.chunks.take(), task.cfg.clone());
        let (engine, tx, id) = (
            self.engine.clone(),
            self.control.tx.clone(),
            self.generation,
        );
        thread::spawn(move || {
            let result = engine.run(&cfg, pcm, chunks, stop, || {
                let _ = tx.send(Mail::Refining(id));
            });
            let _ = tx.send(Mail::Finished(id, Box::new(result)));
        });
    }
    fn finish(&mut self, result: Response) {
        if self.desktop.locked() {
            self.dismiss();
            return;
        }
        let Some(task) = &mut self.task else { return };
        let entry = match result {
            Ok(entry) if !entry.final_transcript.trim().is_empty() => entry,
            Ok(_) => {
                self.abort(Problem::NoSpeech);
                return;
            }
            Err(Failure::Cancelled) => {
                self.dismiss();
                return;
            }
            Err(error) if self.kind == Kind::Dictation => {
                task.missing_model = error == Failure::MissingModel;
                task.expires.get_or_insert_with(|| {
                    Instant::now() + Duration::from_secs(task.cfg.app.retry_expiry_seconds.into())
                });
                if !self.expired() {
                    self.status(Phase::Retry);
                    self.emit(Event::RetryProblem(error));
                }
                return;
            }
            Err(error) => {
                self.abort(Problem::Recognition(error));
                return;
            }
        };
        task.pcm = None;
        if self.kind == Kind::Practice {
            self.clear();
            self.emit(Event::PracticeResult(entry.final_transcript));
            return;
        }
        task.pending = Some((entry, Instant::now() + Duration::from_secs(60)));
        self.deliver();
    }
    fn deliver(&mut self) {
        let Some(task) = &mut self.task else { return };
        let Some((mut entry, deadline)) = task.pending.take() else {
            return;
        };
        let dispatch = Instant::now();
        let result = match task.target.as_mut() {
            Some(target) if dispatch < deadline => target.insert(&entry.final_transcript),
            _ => Delivery::Failed,
        };
        if result == Delivery::AwaitFocus {
            task.pending = Some((entry, deadline));
            if self.phase != Phase::WaitingForFocus {
                self.status(Phase::WaitingForFocus);
            }
            return;
        }
        let delivered = result == Delivery::Inserted;
        let dispatch_ms = dispatch.elapsed().as_secs_f64() * 1000.;
        entry.copied = u8::from(!delivered);
        entry.latency_ms = task.released.elapsed().as_secs_f64() * 1000.;
        let fallback = task.cfg.stt.engine != entry.engine;
        let remember = task.cfg.desktop.history_enabled && self.cfg.desktop.history_enabled;
        self.clear();
        let storage_error = remember
            && self
                .profile
                .load()
                .and_then(|cfg| {
                    if cfg.desktop.history_enabled {
                        History::open(&self.profile)?.record(entry.clone(), true, &cfg.desktop)?;
                    }
                    Ok(())
                })
                .is_err();
        self.emit(Event::Done {
            entry: Box::new(entry),
            dispatch_ms,
            fallback,
            storage_error,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct FakeDesktop(bool);
    impl Desktop for FakeDesktop {
        fn locked(&self) -> bool {
            self.0
        }
        fn select(&self, _: &str, _: Option<&str>) -> Option<Box<dyn Destination>> {
            panic!("No microphone or real desktop during tests")
        }
        fn pause_media(&self) -> Option<Box<dyn Media>> {
            panic!("No media during tests")
        }
    }
    struct Target(Arc<AtomicBool>);
    impl Destination for Target {
        fn insert(&mut self, _: &str) -> Delivery {
            assert!(!self.0.swap(true, Ordering::AcqRel));
            Delivery::Failed
        }
    }
    #[test]
    fn microphone_check_restores_paused_or_stopped_service_even_on_failure() {
        let (root, mut session, events, _) = harness();
        session.dismiss();
        session.profile.input_wav = Some(root.path().join("missing-input.wav"));
        for phase in [Phase::Paused, Phase::Stopped] {
            session.phase = phase;
            session.act(Action::TestMicrophone);
            assert_eq!(session.phase, phase);
            assert!(session.sample_return.is_none());
            let mut started = false;
            while let Ok(event) = events.try_recv() {
                started |= matches!(event, Event::Phase(Phase::Starting, Kind::Microphone));
            }
            assert!(started);
            session.act(Action::Start);
            assert_eq!(session.phase, phase);
        }
    }

    #[test]
    fn cancelling_a_mic_sample_preserves_the_previous_recoverable_transcript() {
        let (_root, mut session, events, _) = harness();
        session.clear();
        session.profile.input_wav = Some(session.profile.data.join("speech.wav"));
        std::fs::write(
            session.profile.input_wav.as_ref().unwrap(),
            crate::audio::wav(&[800; 16000]),
        )
        .unwrap();
        session.act(Action::TestMicrophone);
        assert_eq!(session.phase, Phase::Listening);
        session.act(Action::Cancel);
        assert_eq!(session.phase, Phase::Idle);
        while let Ok(event) = events.try_recv() {
            assert!(!matches!(event, Event::Forget));
        }
        session.act(Action::Lock);
        assert!(matches!(
            events.try_recv(),
            Ok(Event::Phase(Phase::Idle, _))
        ));
        assert!(matches!(events.try_recv(), Ok(Event::Forget)));
    }
    #[test]
    fn installer_never_discards_active_or_recoverable_audio() {
        let (_root, mut session, _, _) = harness();
        assert!(session.reserve_installer().is_none());
        session.phase = Phase::Retry;
        assert!(session.reserve_installer().is_none());
        assert!(session.task.is_some());
        session.dismiss();
        for phase in [
            Phase::Starting,
            Phase::Listening,
            Phase::Processing,
            Phase::Refining,
            Phase::WaitingForFocus,
            Phase::Retry,
        ] {
            session.phase = phase;
            assert!(session.reserve_installer().is_none());
        }
        session.phase = Phase::Idle;
        let permit = session.reserve_installer().unwrap();
        assert!(session.reserve_installer().is_none());
        session.act(Action::Start);
        session.act(Action::TestMicrophone);
        assert_eq!(session.phase, Phase::Idle);
        assert!(session.task.is_none());
        drop(permit);
        assert!(session.reserve_installer().is_some());
    }

    fn harness() -> (tempfile::TempDir, Session, Events, Arc<AtomicBool>) {
        let root = tempfile::tempdir().unwrap();
        let profile = Profile::open(Some(root.path().into())).unwrap();
        let cfg = Arc::new(Config::default());
        let (tx, _) = mpsc::channel();
        let (ui, rx) = async_channel::unbounded();
        let touched = Arc::new(AtomicBool::new(false));
        let task = Recording {
            cfg: cfg.clone(),
            target: Some(Box::new(Target(touched.clone()))),
            capture: None,
            media: None,
            chunks: None,
            preparing: false,
            missing_model: false,
            pending: None,
            pcm: Some(Arc::new(vec![100; 16000])),
            stop: Arc::new(AtomicBool::new(false)),
            expires: None,
            released: Instant::now(),
        };
        let session = Session {
            engine: Engine::new(profile.clone()),
            profile,
            cfg,
            enabled: true,
            desktop: Box::new(FakeDesktop(false)),
            control: Control { tx },
            ui,
            installer: Default::default(),
            sample_return: None,
            phase: Phase::Processing,
            kind: Kind::Dictation,
            shortcut_test: false,
            practice_consent: None,
            held: false,
            gestures: Gestures::default(),
            generation: 1,
            task: Some(task),
        };
        (root, session, rx, touched)
    }
    #[test]
    fn media_worker_is_released_when_the_recording_ends() {
        for action in [Some(Action::Cancel), Some(Action::Lock), None] {
            let (_root, mut session, _events, _) = harness();
            let (tx, rx) = mpsc::channel::<()>();
            session.task.as_mut().unwrap().media = Some(Box::new(tx));
            assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
            if let Some(action) = action {
                session.act(action);
            } else {
                drop(session);
            }
            assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        }
    }
    #[test]
    fn prepare_only_during_eligible_local_dictation() {
        let (_root, mut session, _events, _) = harness();
        let task = session.task.as_mut().unwrap();
        let cfg = Arc::make_mut(&mut task.cfg);
        cfg.app.minimum_recording_ms = 200;
        cfg.stt.engine = "local".into();
        cfg.stt.fallback = "none".into();
        cfg.stt.local_model = "parakeet-110m".into();
        let speech = Level {
            samples: crate::audio::RATE / 5,
            speech: crate::audio::SPEECH,
            ..Level::default()
        };
        assert!(!task.should_prepare(Kind::Microphone, speech));
        assert!(!task.should_prepare(Kind::Practice, speech));
        assert!(!task.should_prepare(
            Kind::Dictation,
            Level {
                speech: 0,
                ..speech
            }
        ));
        assert!(!task.should_prepare(
            Kind::Dictation,
            Level {
                speech: speech.speech - 1,
                ..speech
            }
        ));
        assert!(!task.should_prepare(
            Kind::Dictation,
            Level {
                samples: speech.samples - 1,
                ..speech
            }
        ));
        assert!(!task.should_prepare(
            Kind::Dictation,
            Level {
                full: true,
                ..speech
            }
        ));
        assert!(task.should_prepare(Kind::Dictation, speech));
        task.preparing = true;
        assert!(!task.should_prepare(Kind::Dictation, speech));
        task.preparing = false;
        Arc::make_mut(&mut task.cfg).stt.fallback = "online".into();
        assert!(!task.should_prepare(Kind::Dictation, speech));
        let cfg = Arc::make_mut(&mut task.cfg);
        cfg.stt.engine = "online".into();
        cfg.stt.fallback = "local".into();
        assert!(!task.should_prepare(Kind::Dictation, speech));
    }

    fn result() -> Response {
        Ok(Entry {
            id: "fixture".into(),
            engine: "local".into(),
            final_transcript: "A test.".into(),
            ..Default::default()
        })
    }
    #[test]
    fn secondary_binding_uses_the_opposite_recording_mode() {
        for primary in ["hold", "toggle"] {
            let (_root, mut session, _events, _) = harness();
            session.clear();
            Arc::make_mut(&mut session.cfg).app.recording_mode = primary.into();
            let path = session.profile.data.join("silence.wav");
            std::fs::write(&path, crate::audio::wav(&[0; 16000])).unwrap();
            session.profile.input_wav = Some(path);
            session.act(Action::AlternatePress(None));
            assert_eq!(session.phase, Phase::Listening);
            session.act(Action::Release);
            if primary == "hold" {
                assert_eq!(session.phase, Phase::Listening);
                session.act(Action::AlternatePress(None));
            }
            assert_eq!(session.phase, Phase::Idle);
        }
    }
    #[test]
    fn a_tray_start_can_finish_with_the_shortcut_in_hold_mode() {
        let (_root, mut session, _events, _) = harness();
        session.clear();
        Arc::make_mut(&mut session.cfg).app.recording_mode = "hold".into();
        session.profile.input_wav = Some(session.profile.data.join("silence.wav"));
        std::fs::write(
            session.profile.input_wav.as_ref().unwrap(),
            crate::audio::wav(&[0; 16000]),
        )
        .unwrap();
        session.act(Action::Start);
        session.act(Action::Release);
        assert_eq!(session.phase, Phase::Listening);
        session.act(Action::Press);
        session.act(Action::Release);
        assert_eq!(session.phase, Phase::Idle);
        assert!(session.task.is_none());
    }
    #[test]
    fn tokenized_shortcuts_ignore_reordered_and_duplicate_processes() {
        let (_root, mut session, _rx, _) = harness();
        session.dismiss();
        Arc::make_mut(&mut session.cfg).app.recording_mode = "hold".into();
        session.profile.input_wav = Some(session.profile.data.join("speech.wav"));
        std::fs::write(
            session.profile.input_wav.as_ref().unwrap(),
            crate::audio::wav(&[800; 16000]),
        )
        .unwrap();
        session.act(Action::StopToken(1));
        session.act(Action::StartToken(1, None));
        assert_eq!(session.phase, Phase::Idle);
        session.act(Action::StartToken(2, None));
        assert_eq!(session.phase, Phase::Listening);
        session.act(Action::StopToken(1));
        session.act(Action::Press);
        session.act(Action::Release);
        session.act(Action::CancelToken(1));
        assert_eq!(session.phase, Phase::Listening);
        session.act(Action::CancelToken(2));
        assert_eq!(session.phase, Phase::Idle);
        session.act(Action::StartToken(2, None));
        assert_eq!(session.phase, Phase::Idle);
        for token in 3..3000 {
            session.act(Action::StopToken(token));
        }
        assert_eq!(session.gestures.seen.len(), 1024);
    }
    #[test]
    fn late_work_cannot_deliver_or_persist() {
        for action in [Action::Lock, Action::Cancel, Action::Pause] {
            let (_root, mut session, _rx, touched) = harness();
            let stop = session.task.as_ref().unwrap().stop.clone();
            session.act(action);
            assert!(stop.load(Ordering::Acquire));
            assert_ne!(session.generation, 1);
            session.finish(result());
            assert!(!touched.load(Ordering::Acquire));
            assert!(!session.profile.data.join("history.sqlite3").exists());
        }
    }
    #[test]
    fn practice_needs_consent_and_never_inserts_or_saves() {
        let (_root, mut session, rx, touched) = harness();
        session.kind = Kind::Practice;
        session.finish(result());
        session.act(Action::Practice {
            allow_upload: false,
        });
        assert_eq!(session.phase, Phase::Idle);
        assert!(matches!(rx.try_recv(), Ok(Event::Phase(Phase::Idle, _))));
        assert!(matches!(rx.try_recv(), Ok(Event::PracticeResult(_))));
        assert!(matches!(rx.try_recv(), Ok(Event::Notice(_))));
        assert!(!touched.load(Ordering::Acquire));
        assert!(!session.profile.data.join("history.sqlite3").exists());
    }
    #[test]
    fn service_stop_discards_audio_and_cannot_be_undone_by_a_late_resume() {
        let (_root, mut session, rx, touched) = harness();
        session.finish(Err(Failure::MissingModel));
        let pending = session.task.as_ref().unwrap().stop.clone();
        session.act(Action::StopService);
        assert!(pending.load(Ordering::Acquire));
        for action in [
            Action::Pause,
            Action::Resume,
            Action::Start,
            Action::Press,
            Action::Retry,
            Action::Cancel,
        ] {
            session.act(action);
            assert_eq!(session.phase, Phase::Stopped);
            assert!(session.task.is_none());
        }
        session.act(Action::Settings);
        assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|e| matches!(e, Event::Settings)));
        session.act(Action::StartService);
        assert_eq!(session.phase, Phase::Idle);
        assert!(!touched.load(Ordering::Acquire));
    }
    #[test]
    fn shortcut_after_switch_starts_fresh_without_rerouting_pending_audio() {
        for (from, to, failure) in [
            ("online", "local", Failure::Timeout),
            ("local", "online", Failure::NoMemory),
        ] {
            let (root, mut session, _rx, _) = harness();
            let path = root.path().join("input.wav");
            session.profile.input_wav = Some(path.clone());
            let old = session.task.as_mut().unwrap();
            Arc::make_mut(&mut old.cfg).stt.engine = from.into();
            let cancelled = old.stop.clone();
            session.finish(Err(failure));
            let mut cfg = (*session.cfg).clone();
            cfg.stt.engine = to.into();
            cfg.stt.local_model = "cohere-transcribe-2.0".into();
            cfg.app.recording_mode = "hold".into();
            session.act(Action::Configure {
                cfg: Arc::new(cfg),
                enabled: true,
            });
            session.act(Action::Press);
            assert_eq!(session.phase, Phase::Retry);
            assert_eq!(session.task.as_ref().unwrap().cfg.stt.engine, from);
            assert!(!cancelled.load(Ordering::Acquire));
            std::fs::write(path, crate::audio::wav(&[800; 16000])).unwrap();
            session.act(Action::Press);
            assert_eq!(session.phase, Phase::Listening);
            assert!(session.held);
            assert!(cancelled.load(Ordering::Acquire));
            let fresh = session.task.as_ref().unwrap();
            assert_eq!(fresh.cfg.stt.engine, to);
            assert!(fresh.pcm.is_none());
            assert!(fresh.expires.is_none());
            session.act(Action::Cancel);
        }
    }
    #[test]
    fn only_a_missing_model_retry_can_adopt_a_new_local_model() {
        for (failure, mode, expected) in [
            (Failure::MissingModel, "local", "parakeet-110m"),
            (Failure::MissingModel, "online", "old"),
            (Failure::Timeout, "local", "old"),
        ] {
            let (_root, mut session, _rx, _) = harness();
            let task = session.task.as_mut().unwrap();
            let stt = &mut Arc::make_mut(&mut task.cfg).stt;
            stt.engine = "local".into();
            stt.local_model = "old".into();
            stt.fallback = "none".into();
            session.finish(Err(failure));
            let mut new = (*session.cfg).clone();
            new.stt.engine = mode.into();
            new.stt.local_model = "parakeet-110m".into();
            new.stt.fallback = "online".into();
            session.act(Action::Configure {
                cfg: Arc::new(new),
                enabled: true,
            });
            let task = session.task.as_ref().unwrap();
            assert_eq!(task.cfg.stt.local_model, expected);
            assert_eq!(task.cfg.stt.engine, "local");
            assert_eq!(task.cfg.stt.fallback, "none");
            assert_eq!(task.pcm.as_ref().unwrap().len(), 16000);
            assert_eq!(session.phase, Phase::Retry);
        }
    }
    #[test]
    fn failed_retry_cannot_extend_the_first_deadline() {
        let (_root, mut session, _rx, _) = harness();
        session.finish(Err(Failure::Timeout));
        let first = session.task.as_ref().unwrap().expires;
        session.finish(Err(Failure::MissingKey));
        assert_eq!(first, session.task.as_ref().unwrap().expires);
        session.task.as_mut().unwrap().expires = Some(Instant::now());
        session.act(Action::Retry);
        assert!(session.task.is_none());
        assert_eq!(session.phase, Phase::Idle);
    }
    #[test]
    fn returning_to_the_original_field_delivers_once_without_retaining_audio() {
        let (_root, mut session, events, touched) = harness();
        let focused = Arc::new(AtomicBool::new(false));
        session.task.as_mut().unwrap().target =
            Some(Box::new(ReturnTarget(focused.clone(), touched.clone())));
        session.finish(result());
        session.poll();
        assert_eq!(session.phase, Phase::WaitingForFocus);
        assert!(session.task.as_ref().unwrap().pcm.is_none());
        assert!(!touched.load(Ordering::Acquire));
        focused.store(true, Ordering::Release);
        session.poll();
        session.poll();
        assert_eq!(session.phase, Phase::Idle);
        assert!(touched.load(Ordering::Acquire));
        assert_eq!(
            std::iter::from_fn(|| events.try_recv().ok())
                .filter(|e| matches!(e, Event::Done { entry, .. } if entry.copied == 0))
                .count(),
            1
        );
    }
    struct ReturnTarget(Arc<AtomicBool>, Arc<AtomicBool>);
    impl Destination for ReturnTarget {
        fn insert(&mut self, _: &str) -> Delivery {
            if !self.0.load(Ordering::Acquire) {
                return Delivery::AwaitFocus;
            }
            assert!(!self.1.swap(true, Ordering::AcqRel));
            Delivery::Inserted
        }
    }
    #[test]
    fn focus_wait_expires_to_home_and_never_inserts_after_cancel_or_lock() {
        for action in [None, Some(Action::Cancel), Some(Action::Lock)] {
            let (_root, mut session, events, touched) = harness();
            let focused = Arc::new(AtomicBool::new(false));
            session.task.as_mut().unwrap().target =
                Some(Box::new(ReturnTarget(focused.clone(), touched.clone())));
            session.finish(result());
            if let Some(action) = action {
                session.act(action);
            } else {
                session.task.as_mut().unwrap().pending.as_mut().unwrap().1 = Instant::now();
                session.poll();
                assert!(
                    std::iter::from_fn(|| events.try_recv().ok())
                        .any(|e| matches!(e, Event::Done { entry, .. } if entry.copied == 1))
                );
            }
            focused.store(true, Ordering::Release);
            session.poll();
            assert_eq!(session.phase, Phase::Idle);
            assert!(!touched.load(Ordering::Acquire));
        }
    }
    #[test]
    fn failed_insertion_does_not_replay_or_override_disabled_history() {
        let (_root, mut session, _rx, touched) = harness();
        Arc::make_mut(&mut session.cfg).desktop.history_enabled = false;
        session.finish(result());
        session.finish(result());
        assert!(touched.load(Ordering::Acquire));
        assert!(!session.profile.data.join("history.sqlite3").exists());
    }
}
