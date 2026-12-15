//! Read-only status for the Linux CLI. The compositor thread can answer
//! while the session is closing a stream or a model is loading. Keep only
//! meter data and timing here, never a recording, field or transcript.
use super::{App, Profile, hyprland};
use crate::{
    audio::Level,
    local::Local,
    models,
    session::{Event, Kind, Phase, Problem},
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Clone, Default)]
pub(crate) struct Report(Arc<Mutex<State>>);

#[derive(Clone, Default)]
struct State {
    local: Option<Local>,
    id: String,
    sequence: u64,
    started: Option<Instant>,
    phase: Phase,
    level: Level,
    outcome: Option<&'static str>,
    error: &'static str,
    notice: Option<String>,
    can_copy: bool,
    finished: bool,
    storage_error: bool,
    metrics: Option<Value>,
    shortcut: Option<String>,
    bound: bool,
}

impl Report {
    pub(crate) fn observe(&self, event: &Event, local: &Local) {
        let mut status = self.0.lock().unwrap_or_else(|e| e.into_inner());
        status.local.get_or_insert_with(|| local.clone());
        status.observe(event);
    }
    pub(super) fn json(&self, p: &Profile, app: &App) -> String {
        // Do not hold the event lock while checking a model receipt.
        let state = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        state.json(p, app).to_string()
    }
}

impl State {
    fn observe(&mut self, event: &Event) {
        match event {
            Event::Phase(phase, kind) => {
                self.phase = *phase;
                self.outcome = None;
                self.notice = None;
                self.error = "";
                self.level = Level::default();
                if *phase == Phase::Starting && *kind == Kind::Dictation {
                    self.id = uuid::Uuid::new_v4().simple().to_string();
                    self.started = Some(Instant::now());
                    self.sequence = 0;
                }
            }
            Event::Meter(level) => self.level = *level,
            Event::Notice(notice) if notice.kind == Kind::Dictation => {
                self.notice = Some(notice.problem.message());
                self.error = match notice.problem {
                    Problem::NoSpeech => "",
                    Problem::Microphone => "microphone",
                    Problem::Disconnect | Problem::Interrupted => "capture",
                    Problem::Recognition(failure) => failure.kind(),
                    Problem::Expired => "expired",
                    Problem::Consent => "consent",
                };
                self.outcome = Some(if notice.problem == Problem::NoSpeech {
                    "no_speech"
                } else {
                    "error"
                });
            }
            Event::RetryProblem(error) => {
                self.notice = Some(error.retry_guidance());
                self.error = error.kind();
            }
            Event::ShortcutLabel(value) => self.shortcut = Some(value.clone()),
            Event::ShortcutStatus(value) => {
                self.shortcut = None;
                self.bound = value.is_ok();
            }
            Event::Done {
                entry,
                dispatch_ms,
                storage_error,
                fallback,
            } => {
                self.storage_error = *storage_error;
                self.finished = true;
                self.can_copy = entry.copied != 0;
                self.outcome = Some(if self.can_copy {
                    "ready_to_copy"
                } else if *fallback {
                    if entry.engine == "local" {
                        "success_fallback_local"
                    } else {
                        "success_fallback_online"
                    }
                } else if entry.refined == 0 {
                    "unrefined"
                } else {
                    "success"
                });
                let mut metrics = json!({
                    "capture_ms":entry.duration_ms,
                    "release_to_dispatch_ms":entry.latency_ms,
                    "insertion_dispatch_ms":dispatch_ms,
                    "visible_insertion_observed":false,
                    "clipboard_fallback":false,
                    "engine":entry.engine,
                    "word_count":entry.word_count,
                });
                if *fallback {
                    metrics["fallback"] = json!(entry.engine);
                }
                self.metrics = Some(metrics);
            }
            Event::Forget => {
                self.can_copy = false;
                self.finished = false;
                self.outcome = None;
                self.started = None;
            }
            _ => return,
        }
        self.sequence = self.sequence.wrapping_add(1);
    }

    fn engine(&self, profile: &Profile) -> Value {
        let Ok(cfg) = profile.load() else {
            return json!({"state":"error","message":"Settings need attention"});
        };
        if cfg.stt.engine != "local" {
            return json!({"kind":"online","model":null,"state":"ready","message":""});
        }
        let id = cfg.stt.local_model;
        let (state, message) = if id.is_empty() {
            ("missing", "")
        } else if let Some(active) = self
            .local
            .as_ref()
            .and_then(Local::loaded)
            .filter(|a| a.id == id)
        {
            let device = match active.device.as_str() {
                "cpu" => "Using CPU",
                "cuda" => "Using NVIDIA CUDA",
                "vulkan" => "Using Vulkan GPU",
                _ => "",
            };
            ("ready", device)
        } else if models::find(&id).is_some_and(|model| model.installed(profile, false)) {
            ("unloaded", "")
        } else {
            ("missing", "Speech model not downloaded")
        };
        json!({"kind":"local","model":(!id.is_empty()).then_some(id),"state":state,"message":message})
    }

    fn json(&self, profile: &Profile, app: &App) -> Value {
        let state = self.outcome.unwrap_or(match self.phase {
            Phase::Idle | Phase::Paused | Phase::Stopped => "idle",
            Phase::Starting => "starting",
            Phase::Listening if self.level.speaking => "recording",
            Phase::Listening => "listening",
            Phase::Processing => "processing",
            Phase::Refining => "refining",
            Phase::Retry if self.error == "missing_model" => "missing_model",
            Phase::Retry => "error",
        });
        let native = hyprland(&app.backend);
        let shortcut_mode = if native {
            "native"
        } else if self.bound {
            "portal"
        } else {
            "manual"
        };
        let mut result = json!({
            "state":state, "paused":self.phase==Phase::Paused, "running":self.phase!=Phase::Stopped,
            "pending_audio":matches!(self.phase,Phase::Processing|Phase::Refining|Phase::Retry),
            "error_kind":self.error,"can_copy":self.can_copy,"storage_error":self.storage_error,
            "feedback":{
                "state":state,"sequence":self.sequence,"error_code":self.error,
                "session_id":if self.id.is_empty() { "idle" } else { &self.id },
                "elapsed_ms":self.started.map_or(0, |start| start.elapsed().as_millis() as u64),
                "level":self.level.bars[16], "history":self.level.bars, "output":"",
            },
            "metrics":self.metrics.iter().collect::<Vec<_>>(),
            "hotkey":app.hotkey, "recording_mode":app.recording_mode,
            "backend":if native { "hyprland" } else { "portable" },
            "shortcut_mode":shortcut_mode,
            "shortcut_description":self.shortcut.as_ref().unwrap_or(&app.hotkey),
            "engine":self.engine(profile),
        });
        if self.finished {
            result["finished_session"] = json!(self.id);
        }
        if let Some(notice) = &self.notice {
            result["notice"] = json!(notice);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{history::Entry, online::Failure};

    #[test]
    fn status_reports_dispatched_time_and_retry_without_text_or_audio() {
        let root = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(root.path().into())).unwrap();
        let mut cfg = p.load().unwrap();
        cfg.stt.engine = "local".into();
        cfg.stt.local_model = "parakeet-110m".into();
        p.save(&cfg).unwrap();
        let mut state = State::default();
        state.observe(&Event::Phase(Phase::Starting, Kind::Dictation));
        state.observe(&Event::Phase(Phase::Retry, Kind::Dictation));
        state.observe(&Event::RetryProblem(Failure::MissingModel));
        let status = state.json(&p, &cfg.app);
        assert_eq!(status["state"], "missing_model");
        assert_eq!(status["pending_audio"], true);
        assert_eq!(status["engine"]["message"], "Speech model not downloaded");
        state.observe(&Event::Phase(Phase::Idle, Kind::Dictation));
        state.observe(&Event::Done {
            entry: Box::new(Entry {
                copied: 1,
                final_transcript: "not in the report".into(),
                duration_ms: 1050.,
                latency_ms: 315.,
                ..Default::default()
            }),
            dispatch_ms: 4.,
            fallback: false,
            storage_error: false,
        });
        let status = state.json(&p, &cfg.app);
        assert_eq!(status["state"], "ready_to_copy");
        assert_eq!(status["metrics"][0]["release_to_dispatch_ms"], 315.);
        assert_eq!(status["metrics"][0]["visible_insertion_observed"], false);
        assert!(!status.to_string().contains("not in the report"));
        state.observe(&Event::Forget);
        assert_eq!(state.json(&p, &cfg.app)["can_copy"], false);
    }
}
