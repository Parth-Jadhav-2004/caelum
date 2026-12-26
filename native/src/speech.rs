//! One recognition path for dictation and consented practice. A fallback
//! changes the cleanup policy, model label and history pricing together.
use crate::{
    audio::RATE,
    chunks::Chunks,
    config::Config,
    history::Entry,
    local::Local,
    online::{Failure, Online, Transcript, check},
    profile::Profile,
    quality,
};
use std::sync::{Arc, OnceLock, atomic::AtomicBool};

type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone)]
pub struct Engine {
    pub local: Local,
    profile: Profile,
    online: Arc<OnceLock<Result<Online>>>,
}

impl Engine {
    pub fn new(profile: Profile) -> Self {
        Self {
            local: Local::new(profile.clone()),
            profile,
            online: Arc::new(OnceLock::new()),
        }
    }
    pub fn online(&self) -> Result<&Online> {
        self.online
            .get_or_init(|| Online::new(self.profile.clone()))
            .as_ref()
            .map_err(|e| *e)
    }
    pub fn verify(&self, cfg: &Config, stop: Arc<AtomicBool>) -> Result<()> {
        if cfg.stt.engine == "local" || cfg.stt.fallback == "local" {
            self.local.prepare(&cfg.stt, stop.clone())?;
        }
        check(&stop)?;
        if cfg.stt.engine == "online" || cfg.stt.fallback == "online" {
            self.online()?.verify(cfg)?;
        }
        check(&stop)
    }
    pub fn chunks(&self, cfg: &Config) -> Option<Chunks> {
        if Chunks::enabled(cfg) {
            Chunks::start(cfg, self.online().ok()?.clone())
        } else {
            None
        }
    }
    pub fn run(
        &self,
        cfg: &Config,
        pcm: Arc<Vec<i16>>,
        chunks: Option<Chunks>,
        stop: Arc<AtomicBool>,
        refining: impl FnOnce(),
    ) -> Result<Entry> {
        check(&stop)?;
        let decode = |engine: &str| -> Result<Transcript> {
            check(&stop)?;
            if engine == "local" {
                self.local.transcribe(cfg, pcm.clone(), stop.clone())
            } else {
                self.online()?.recognize(&cfg.stt, &pcm, 0, &stop)
            }
        };
        let mut engine = cfg.stt.engine.as_str();
        let result = chunks
            .and_then(|c| c.finish(&pcm, &stop))
            .map_or_else(|| decode(engine), Ok);
        let transcript = match result {
            Err(e) if e.fallback(engine, &cfg.stt.fallback) => {
                engine = &cfg.stt.fallback;
                decode(engine)?
            }
            other => other?,
        };
        check(&stop)?;
        let language = if transcript.language.is_empty() {
            cfg.stt.language.clone()
        } else {
            transcript.language
        };
        let (text, refined) = if engine == "local" {
            (
                quality::offline(&transcript.text, &language, &cfg.cleanup.replacements),
                false,
            )
        } else {
            self.online()?
                .cleanup(&cfg.cleanup, &transcript.text, &language, &stop, refining)?
        };
        check(&stop)?;
        Ok(Entry {
            id: uuid::Uuid::new_v4().simple().to_string(),
            word_count: text.split_whitespace().count() as i64,
            final_transcript: text,
            engine: engine.into(),
            language,
            stt_model: if engine == "local" {
                cfg.stt.local_model.clone()
            } else {
                cfg.stt.model.clone()
            },
            cleanup_model: if engine == "local" {
                String::new()
            } else {
                cfg.cleanup.model.clone()
            },
            refined: u8::from(refined),
            duration_ms: pcm.len() as f64 * 1000. / RATE as f64,
            ..Entry::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_chunked_cloud_without_fallback_initializes_uploads() {
        let root = tempfile::tempdir().unwrap();
        let profile = Profile::open(Some(root.path().into())).unwrap();
        for (route, fallback) in [
            ("local", "none"),
            ("local", "online"),
            ("online", "local"),
            ("online", "none"),
        ] {
            for strategy in ["single", "chunked"] {
                let engine = Engine::new(profile.clone());
                let mut cfg = Config::default();
                cfg.app.strategy = strategy.into();
                cfg.stt.engine = route.into();
                cfg.stt.fallback = fallback.into();
                let expected = (strategy, route, fallback) == ("chunked", "online", "none");
                assert_eq!(engine.chunks(&cfg).is_some(), expected);
                assert_eq!(engine.online.get().is_some(), expected);
                assert_eq!(
                    Chunks::start(&cfg, Online::new(profile.clone()).unwrap()).is_some(),
                    expected
                );
            }
        }
    }

    #[test]
    fn offline_missing_model_and_cancellation_never_init_network() {
        let root = tempfile::tempdir().unwrap();
        let engine = Engine::new(Profile::open(Some(root.path().into())).unwrap());
        let mut cfg = Config::default();
        cfg.stt.engine = "local".into();
        for (cancelled, error) in [(false, Failure::MissingModel), (true, Failure::Cancelled)] {
            let res = engine.run(
                &cfg,
                Arc::new(vec![1; 16000]),
                None,
                Arc::new(AtomicBool::new(cancelled)),
                || panic!(),
            );
            assert_eq!(res.err(), Some(error));
            assert!(engine.online.get().is_none());
        }
    }
}
