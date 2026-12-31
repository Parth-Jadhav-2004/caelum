//! Network requests run on speech workers. Only bounded, uncompressed UTF-8
//! responses are accepted, and no error returned to the UI contains a body or key.
use crate::{
    audio::{self, RATE},
    config::{Cleanup, Config, Speech, validate_url},
    credentials,
    profile::Profile,
    quality,
};
use reqwest::{
    blocking::{
        Client, RequestBuilder,
        multipart::{Form, Part},
    },
    header, redirect,
};
use serde_json::{Value, json};
use std::{
    fmt,
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const GROQ: &str = "https://api.groq.com/openai/v1";
pub const OPENROUTER: &str = "https://openrouter.ai/api/v1";
pub const OPENAI: &str = "https://api.openai.com/v1";

fn catalog_path(base: &str, speech: bool) -> &'static str {
    if speech && base.trim_end_matches('/') == OPENROUTER {
        "audio/transcriptions/models"
    } else {
        "models"
    }
}

const MIB: u64 = 1_048_576;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, PartialEq, Debug, Eq)]
pub enum Failure {
    Invalid,
    MissingKey,
    KeyStore,
    Denied,
    InvalidKey,
    Quota,
    RateLimit,
    Model,
    Timeout,
    Offline,
    Unavailable,
    Cancelled,
    MissingModel,
    LocalSetup,
    LocalDecode,
    LocalTimeout,
    UnsupportedLanguage,
    NoMemory,
}
impl Failure {
    pub fn kind(self) -> &'static str {
        match self {
            Self::Invalid => "invalid_response",
            Self::MissingKey => "missing_key",
            Self::KeyStore => "key_store",
            Self::Denied => "denied",
            Self::InvalidKey => "invalid_key",
            Self::Quota => "quota",
            Self::RateLimit => "rate_limit",
            Self::Model => "model",
            Self::Timeout => "timeout",
            Self::Offline => "offline",
            Self::Unavailable => "unavailable",
            Self::Cancelled => "cancelled",
            Self::MissingModel => "missing_model",
            Self::LocalSetup => "local_setup",
            Self::LocalDecode => "local_decode",
            Self::LocalTimeout => "local_timeout",
            Self::UnsupportedLanguage => "language",
            Self::NoMemory => "memory",
        }
    }
    pub fn fallback(self, requested: &str, allowed: &str) -> bool {
        match (requested, allowed) {
            ("online", "local") => matches!(self, Self::Offline | Self::Timeout | Self::Quota),
            ("local", "online") => matches!(
                self,
                Self::MissingModel | Self::LocalSetup | Self::NoMemory | Self::UnsupportedLanguage
            ),
            _ => false,
        }
    }
    pub fn retry_guidance(self) -> String {
        let message = match self {
            Self::InvalidKey => "Replace the key in Models → Manage keys, then retry.",
            Self::MissingKey => "Add the key in Models → Manage keys, then retry.",
            Self::Quota => "Check provider usage or billing before retrying.",
            Self::RateLimit => "Wait for the provider rate limit to reset, then retry.",
            Self::Offline => "Check your network connection, then retry.",
            Self::Timeout => "The provider timed out. Retry when the connection is stable.",
            Self::Model => "Choose an available model in Models.",
            Self::MissingModel => return "Open Caelum to download a speech model.".into(),
            Self::NoMemory => {
                "Not enough memory. Close other apps or choose a smaller model, then retry."
            }
            Self::UnsupportedLanguage => "Select a language supported by this model, then retry.",
            Self::LocalSetup => "Speech model needs attention. Open Models and check files.",
            _ => "Retry or cancel before the recording expires.",
        };
        format!("{message} Pending audio stays in memory only.")
    }
    fn http(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_connect() {
            Self::Offline
        } else {
            Self::Unavailable
        }
    }
    fn response(status: u16, body: &Value) -> Self {
        if matches!(status, 403 | 429)
            && matches!(
                body["error"]["code"].as_str(),
                Some("insufficient_quota" | "quota_exceeded" | "billing_hard_limit_reached")
            )
        {
            return Self::Quota;
        }
        match status {
            401 => Self::InvalidKey,
            403 => Self::Denied,
            402 => Self::Quota,
            429 => Self::RateLimit,
            404 => Self::Model,
            _ => Self::Unavailable,
        }
    }
}
impl std::error::Error for Failure {}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self{
            Self::Invalid=>"The provider returned an invalid or oversized response.",
            Self::MissingKey=>"Add the provider key in Models.",
            Self::KeyStore=>"Could not unlock the saved key. Check key storage in Models.",
            Self::Denied=>"Access denied. Check the key permissions.",
            Self::InvalidKey=>"Invalid provider key. Update the key in Models.",
            Self::Quota=>"Provider quota exhausted. Check usage or billing.",
            Self::RateLimit=>"The provider is rate limiting requests. Retry later.",
            Self::Model=>"Provider model or endpoint unavailable. Check Models.",
            Self::Timeout=>"The provider timed out. Retry or discard the recording.",
            Self::Offline=>"Provider unreachable. Check the connection.",
            Self::Unavailable=>"The provider is unavailable. Try again.",
            Self::Cancelled=>"Recording cancelled.",
            Self::MissingModel=>"Download a speech model first.",
            Self::LocalSetup=>"The local model could not load. Check files, the selected device and the decoder installation.",
            Self::LocalDecode=>"Could not make sense of that speech. Try recording again.",
            Self::LocalTimeout=>"The local model timed out. Try again or choose a smaller model.",
            Self::UnsupportedLanguage=>"Choose a language supported by this model.",
            Self::NoMemory=>"There is not enough memory for this model. Close apps or select a smaller model."
        })
    }
}
pub fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

#[derive(Default, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Word {
    pub word: String,
    pub start: f64,
    pub end: f64,
}
#[derive(Default, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Transcript {
    pub text: String,
    pub words: Vec<Word>,
    pub language: String,
    pub start: usize,
}
#[derive(Clone)]
pub struct Online {
    client: Client,
    profile: Profile,
    trial: Option<std::sync::Arc<TrialKeys>>,
    metrics: Option<std::sync::Arc<Metrics>>,
}
#[derive(Default)]
struct Metrics {
    calls: std::sync::atomic::AtomicU64,
    audio: std::sync::atomic::AtomicU64,
}
pub type TrialKeys = std::collections::BTreeMap<String, zeroize::Zeroizing<String>>;

fn parse(bytes: &[u8]) -> Result<Value> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let (mut depth, mut separators, mut escaped, mut string) = (0i32, 0usize, false, false);
    for &b in bytes {
        if string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                string = false;
            }
        } else {
            match b {
                b'"' => string = true,
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth -= 1,
                b',' | b':' => separators += 1,
                _ => (),
            }
            if !(0..=24).contains(&depth) || separators > 100_000 {
                return Err(Failure::Invalid);
            }
        }
    }
    fn bounded(v: &Value) -> bool {
        match v {
            Value::Number(n) => n.as_f64().is_some_and(|v| v.abs() <= 1e15),
            Value::Object(o) => o.values().all(bounded),
            Value::Array(a) => a.iter().all(bounded),
            _ => true,
        }
    }
    let body: Value = serde_json::from_slice(bytes).map_err(|_| Failure::Invalid)?;
    if !bounded(&body) {
        return Err(Failure::Invalid);
    }
    Ok(body)
}
fn string(v: &Value, limit: usize) -> Result<&str> {
    v.as_str()
        .filter(|s| s.chars().count() <= limit)
        .ok_or(Failure::Invalid)
}
fn number(v: &Value, min: f64, max: f64) -> Result<f64> {
    v.as_f64()
        .filter(|n| (min..=max).contains(n))
        .ok_or(Failure::Invalid)
}
fn array(v: Option<&Value>, limit: usize) -> Result<&[Value]> {
    match v {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .filter(|a| a.len() <= limit)
            .map(Vec::as_slice)
            .ok_or(Failure::Invalid),
    }
}
fn transcript(body: &Value, start: usize, len: usize) -> Result<Transcript> {
    let raw = string(&body["text"], 262144)?.replace("\r\n", "\n");
    let mut text = if !raw.contains('\n') && !raw.starts_with("  ") && !raw.starts_with('\t') {
        raw.trim_matches(' ').to_owned()
    } else {
        raw
    };
    let language = body
        .get("language")
        .map(|s| string(s, 128))
        .transpose()?
        .unwrap_or_default()
        .to_owned();
    let mut words = Vec::new();
    let max = 1. + len as f64 / RATE as f64;
    let offset = start as f64 / RATE as f64;
    for item in array(body.get("words"), 20_000)? {
        let word = string(&item["word"], 1024)?.to_owned();
        let from = number(&item["start"], 0., max)?;
        let end = number(&item["end"], from, max)?;
        words.push(Word {
            word,
            start: from + offset,
            end: end + offset,
        });
    }
    let segments = array(body.get("segments"), 10_000)?;
    let mut silence = !segments.is_empty();
    for segment in segments {
        if !segment.is_object() {
            return Err(Failure::Invalid);
        }
        let prob = segment
            .get("no_speech_prob")
            .map(|v| number(v, 0., 1.))
            .transpose()?
            .unwrap_or(0.);
        silence &= prob > 0.85;
    }
    if silence || text.trim().is_empty() {
        text.clear();
        words.clear();
    }
    Ok(Transcript {
        text,
        words,
        language,
        start,
    })
}

pub fn needs_consent(cfg: &Cleanup) -> bool {
    format!("{} {}", cfg.base_url, cfg.model)
        .to_ascii_lowercase()
        .contains("contributor")
        && cfg.contributor_consent != consent_scope(cfg)
}
pub fn consent_scope(cfg: &Cleanup) -> String {
    format!("{}|{}", cfg.base_url.trim_end_matches('/'), cfg.model)
}

impl Online {
    pub fn new(profile: Profile) -> Result<Self> {
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .pool_max_idle_per_host(3)
            .user_agent(concat!("Caelum/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(Failure::http)?;
        Ok(Self {
            client,
            profile,
            trial: None,
            metrics: None,
        })
    }
    pub(crate) fn metered(&self) -> Self {
        Self {
            metrics: Some(Default::default()),
            ..self.clone()
        }
    }
    pub(crate) fn counts(&self) -> (u64, u64) {
        self.metrics.as_ref().map_or((0, 0), |m| {
            (
                m.calls.load(Ordering::Relaxed),
                m.audio.load(Ordering::Relaxed),
            )
        })
    }
    fn send(
        &self,
        req: RequestBuilder,
        (key_name, base_url): (&str, &str),
        deadline: Instant,
        limit: u64,
        stop: &AtomicBool,
        audio_bytes: u64,
    ) -> Result<(Value, u16, Duration)> {
        check(stop)?;
        let saved;
        let key = if let Some(value) = self.trial.as_ref().and_then(|keys| keys.get(key_name)) {
            value
        } else {
            saved = credentials::lookup_for(&self.profile, key_name, base_url)
                .map_err(|_| Failure::KeyStore)?
                .ok_or(Failure::MissingKey)?;
            &saved
        };
        check(stop)?;
        let timeout = deadline
            .checked_duration_since(Instant::now())
            .ok_or(Failure::Timeout)?;
        if let Some(m) = &self.metrics {
            m.calls.fetch_add(1, Ordering::Relaxed);
            m.audio.fetch_add(audio_bytes, Ordering::Relaxed);
        }
        let response = req
            .timeout(timeout)
            .header(header::ACCEPT_ENCODING, "identity")
            .bearer_auth(key.as_str())
            .send()
            .map_err(Failure::http)?;
        check(stop)?;
        let status = response.status().as_u16();
        if response
            .headers()
            .get(header::CONTENT_ENCODING)
            .is_some_and(|e| !e.as_bytes().eq_ignore_ascii_case(b"identity"))
            || response.content_length().is_some_and(|n| n > limit)
        {
            return Err(Failure::Invalid);
        }
        let retry = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| {
                s.parse::<f64>()
                    .ok()
                    .and_then(|n| Duration::try_from_secs_f64(n).ok())
                    .or_else(|| {
                        let when = chrono::DateTime::parse_from_rfc2822(s).ok()?;
                        (when.to_utc() - chrono::Utc::now()).to_std().ok()
                    })
            })
            .unwrap_or_default();
        let mut data = Vec::new();
        response
            .take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::TimedOut {
                    Failure::Timeout
                } else {
                    Failure::Unavailable
                }
            })?;
        check(stop)?;
        if data.len() as u64 > limit {
            return Err(Failure::Invalid);
        }
        let body = match parse(&data) {
            Ok(v) => v,
            Err(_) if status >= 400 => Value::Null,
            Err(e) => return Err(e),
        };
        Ok((body, status, retry))
    }
    pub fn models(&self, base: &str, key: &str) -> Result<Vec<String>> {
        self.catalog(base, key, false)
    }

    pub fn speech_models(&self, speech: &Speech) -> Result<Vec<String>> {
        self.catalog(&speech.base_url, &speech.key_env, true)
    }

    fn catalog(&self, base: &str, key: &str, speech: bool) -> Result<Vec<String>> {
        validate_url(base).map_err(|_| Failure::Model)?;
        let base = base.trim_end_matches('/');
        let get = |path: &str, limit| {
            let req = self.client.get(format!("{base}/{path}"));
            let (body, status, _) = self.send(
                req,
                (key, base),
                Instant::now() + Duration::from_secs(10),
                limit,
                &AtomicBool::new(false),
                0,
            )?;
            if !(200..300).contains(&status) {
                return Err(Failure::response(status, &body));
            }
            Ok(body)
        };
        // OpenRouter publishes its catalogs even to unauthenticated clients.
        if base == OPENROUTER && !get("key", 65536)?["data"].is_object() {
            return Err(Failure::InvalidKey);
        }
        let body = get(
            catalog_path(base, speech),
            if base == OPENROUTER { 4 * MIB } else { MIB },
        )?;
        let mut names = Vec::new();
        for row in array(Some(&body["data"]), 10_000)? {
            names.push(string(&row["id"], 512)?.to_owned());
        }
        names.sort();
        Ok(names)
    }
    /// Validate submitted replacements against both service lists before
    /// touching the existing credentials. Never share trial keys with ongoing
    /// dictations, retries, redirects, or another model list request.
    pub fn validate_keys(&self, cfg: &Config, keys: TrialKeys, stop: &AtomicBool) -> Result<()> {
        check(stop)?;
        cfg.validate().map_err(|_| Failure::Model)?;
        if needs_consent(&cfg.cleanup) {
            return Err(Failure::Denied);
        }
        if keys.iter().any(|(name, value)| {
            (name != &cfg.stt.key_env
                && (name != &cfg.cleanup.key_env || cfg.cleanup.model.is_empty()))
                || value.is_empty()
                || value.contains(|c: char| c.is_control() || c.is_whitespace())
        }) {
            return Err(Failure::InvalidKey);
        }
        let trial = Self {
            metrics: None,
            client: self.client.clone(),
            profile: self.profile.clone(),
            trial: Some(std::sync::Arc::new(keys)),
        };
        let s = &cfg.stt;
        let c = &cfg.cleanup;
        let speech = trial.speech_models(s)?;
        check(stop)?;
        if s.model.is_empty() || !speech.contains(&s.model) {
            return Err(Failure::Model);
        }
        if !c.model.is_empty() && !trial.models(&c.base_url, &c.key_env)?.contains(&c.model) {
            return Err(Failure::Model);
        }
        check(stop)?;
        if let Some(keys) = trial.trial.as_ref() {
            for (name, value) in keys.iter() {
                let base_urls = [
                    (name == &s.key_env).then_some(s.base_url.as_str()),
                    (!c.model.is_empty() && name == &c.key_env).then_some(c.base_url.as_str()),
                ]
                .into_iter()
                .flatten();
                credentials::save_for(&self.profile, name, value, base_urls)
                    .map_err(|_| Failure::KeyStore)?;
            }
        }
        Ok(())
    }
    pub fn verify(&self, cfg: &Config) -> Result<()> {
        let s = &cfg.stt;
        let c = &cfg.cleanup;
        if s.model.is_empty() || !self.speech_models(s)?.contains(&s.model) {
            return Err(Failure::Model);
        }
        if !c.model.is_empty() && !self.models(&c.base_url, &c.key_env)?.contains(&c.model) {
            return Err(Failure::Model);
        }
        Ok(())
    }
    pub fn recognize(
        &self,
        cfg: &Speech,
        pcm: &[i16],
        start: usize,
        stop: &AtomicBool,
    ) -> Result<Transcript> {
        check(stop)?;
        validate_url(&cfg.base_url).map_err(|_| Failure::Model)?;
        let url = format!(
            "{}/audio/transcriptions",
            cfg.base_url.trim_end_matches('/')
        );
        let deadline = Instant::now() + Duration::from_secs_f64(cfg.timeout_seconds);
        // The script selects a local decoder variant. Only send the base
        // language as the Cloud hint, including on fallback and retries.
        let language = cfg
            .language
            .trim()
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        for attempt in 0..3 {
            check(stop)?;
            let mut form = Form::new().text("model", cfg.model.clone());
            // Other OpenAI-compatible services may only support plain JSON.
            let base = cfg.base_url.trim_end_matches('/');
            if base == GROQ || (base == OPENAI && cfg.model == "whisper-1") {
                form = form
                    .text("response_format", "verbose_json")
                    .text("timestamp_granularities[]", "word")
                    .text("timestamp_granularities[]", "segment");
            }
            for (k, v) in [("language", &language), ("prompt", &cfg.vocabulary)] {
                if !v.is_empty() {
                    form = form.text(k, v.clone());
                }
            }
            let file = Part::bytes(audio::wav(pcm))
                .file_name("dictation.wav")
                .mime_str("audio/wav")
                .map_err(Failure::http)?;
            let req = self.client.post(&url).multipart(form.part("file", file));
            let (body, status, retry) = self.send(
                req,
                (&cfg.key_env, &cfg.base_url),
                deadline,
                4 * MIB,
                stop,
                pcm.len() as u64 * 2 + 44,
            )?;
            if (200..300).contains(&status) {
                return transcript(&body, start, pcm.len());
            }
            let err = Failure::response(status, &body);
            if attempt == 2
                || err == Failure::Quota
                || !matches!(status, 429 | 500 | 502 | 503 | 504)
            {
                return Err(err);
            }
            let delay = retry.max(Duration::from_millis(150 << attempt));
            if delay >= deadline.saturating_duration_since(Instant::now()) {
                return Err(Failure::Timeout);
            }
            let until = Instant::now() + delay;
            while Instant::now() < until {
                check(stop)?;
                std::thread::sleep(
                    until
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(30)),
                );
            }
        }
        Err(Failure::Unavailable)
    }
    fn refine(
        &self,
        cfg: &Cleanup,
        content: &str,
        formatted_chars: usize,
        stop: &AtomicBool,
    ) -> Result<String> {
        let url = validate_url(&cfg.base_url).map_err(|_| Failure::Model)?;
        let host = url.host_str().unwrap_or("");
        let openai = host == "api.openai.com";
        let mut request = json!({
            "model":cfg.model,
            "messages":[{"role":"system","content":quality::PROMPT},{"role":"user","content":content}]
        });
        request[if openai {
            "max_completion_tokens"
        } else {
            "max_tokens"
        }] = json!((formatted_chars * 2).clamp(256, 8192));
        if openai {
            request["store"] = json!(false);
        }
        if !cfg.reasoning_effort.is_empty()
            && (host != "api.groq.com"
                || matches!(
                    cfg.model.as_str(),
                    "openai/gpt-oss-20b" | "openai/gpt-oss-120b"
                ) && matches!(cfg.reasoning_effort.as_str(), "low" | "medium" | "high"))
        {
            request["reasoning_effort"] = json!(cfg.reasoning_effort);
        }
        let deadline = Instant::now() + Duration::from_secs_f64(cfg.timeout_seconds);
        let req = self
            .client
            .post(format!(
                "{}/chat/completions",
                cfg.base_url.trim_end_matches('/')
            ))
            .json(&request);
        let (body, status, _) =
            self.send(req, (&cfg.key_env, &cfg.base_url), deadline, MIB, stop, 0)?;
        if !(200..300).contains(&status) {
            return Err(Failure::response(status, &body));
        }
        let choice = array(body.get("choices"), 16)?
            .first()
            .ok_or(Failure::Invalid)?;
        if !choice["finish_reason"].is_null() && string(&choice["finish_reason"], 64)? == "length" {
            return Err(Failure::Invalid);
        }
        Ok(string(&choice["message"]["content"], 262144)?.into())
    }
    pub fn cleanup(
        &self,
        cfg: &Cleanup,
        dictated: &str,
        language: &str,
        stop: &AtomicBool,
        refining: impl FnOnce(),
    ) -> Result<(String, bool)> {
        check(stop)?;
        let raw = quality::commands(dictated, language);
        // Explicit list cues work even with remote cleanup disabled.
        let mut text = quality::spoken_list(&raw, language);
        let mut refined = text != raw;
        if !refined
            && !cfg.model.is_empty()
            && !raw.trim().is_empty()
            && raw != "- "
            && !needs_consent(cfg)
        {
            let explicit = raw != dictated;
            let mut content = raw.as_str();
            if explicit {
                while let Some((head, tail)) = content.rsplit_once('\n') {
                    if !matches!(tail.trim(), "" | "-") {
                        break;
                    }
                    content = head;
                }
                content = content.trim();
            }
            if !content.is_empty() {
                refining();
                // The budget includes the dictated layout retained here,
                // even when the provider receives trimmed text.
                if let Ok(candidate) = self.refine(cfg, content, raw.chars().count(), stop) {
                    let result = if content.trim() == content {
                        candidate.trim()
                    } else {
                        &candidate
                    };
                    if quality::validate(content, result, explicit) {
                        text = raw.replacen(content, result, 1);
                        refined = true;
                    }
                }
            }
        }
        check(stop)?;
        if cfg.online_replacements {
            text = quality::replace(&text, &cfg.replacements, None).0;
        }
        Ok((text, refined))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lists_work_without_remote_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let online = Online::new(Profile::open(Some(dir.path().into())).unwrap()).unwrap();
        let cfg = Cleanup {
            model: String::new(),
            ..Cleanup::default()
        };
        for (spoken, expected) in [
            (
                "Bullet points: first point was tea, second one was coffee.",
                "Bullet points:\n\n- Tea\n- Coffee",
            ),
            (
                "Steps first open settings second choose audio",
                "Steps:\n\n1. Open settings\n2. Choose audio",
            ),
            (
                "I first noticed it on Monday.",
                "I first noticed it on Monday.",
            ),
        ] {
            let (text, _) = online
                .cleanup(&cfg, spoken, "en", &AtomicBool::new(false), || {
                    panic!("unexpected remote cleanup")
                })
                .unwrap();
            assert_eq!(text, expected);
        }
    }
    #[test]
    fn absent_local_weights_are_distinct_from_a_load_failure() {
        assert_eq!(
            Failure::MissingModel.retry_guidance(),
            "Open Caelum to download a speech model."
        );
        assert_eq!(
            Failure::LocalSetup.retry_guidance(),
            "Speech model needs attention. Open Models and check files. Pending audio stays in memory only."
        );
    }

    #[test]
    fn bounded_json_and_schema() {
        assert!(parse(br#"{"data":"[[\"[[[:"}"#).is_ok());
        for bad in [
            vec![0xff],
            br#"{"n":1000000000000001}"#.to_vec(),
            format!("{}{}", "[".repeat(25), "]".repeat(25)).into_bytes(),
        ] {
            assert_eq!(parse(&bad), Err(Failure::Invalid));
        }
        assert!(
            transcript(
                &json!({"text":"x","words":[{"word":"x","start":2,"end":1}]}),
                0,
                10
            )
            .is_err()
        );
        let t = transcript(
            &json!({"text":"x","segments":[{"no_speech_prob":0.99}]}),
            0,
            10,
        )
        .unwrap();
        assert!(t.text.is_empty());
    }
    #[test]
    fn speech_catalog_is_distinct_from_openrouter_chat() {
        assert_eq!(
            catalog_path("https://openrouter.ai/api/v1/", true),
            "audio/transcriptions/models"
        );
        assert_eq!(catalog_path(OPENROUTER, false), "models");
        for base in [GROQ, OPENAI, "https://custom.example/v1"] {
            assert_eq!(catalog_path(base, true), "models");
        }
    }
    #[test]
    fn provider_failures_distinguish_quota_from_rate_limits() {
        for (status, expected) in [
            (401, Failure::InvalidKey),
            (403, Failure::Denied),
            (402, Failure::Quota),
            (429, Failure::RateLimit),
            (503, Failure::Unavailable),
            (404, Failure::Model),
        ] {
            assert_eq!(Failure::response(status, &json!({})), expected);
        }
        for status in [403, 429] {
            for code in [
                "insufficient_quota",
                "quota_exceeded",
                "billing_hard_limit_reached",
            ] {
                assert_eq!(
                    Failure::response(status, &json!({"error":{"code":code}})),
                    Failure::Quota
                );
            }
        }
    }

    #[test]
    fn contributor_consent_is_bound_to_endpoint_and_model() {
        let mut cfg = Cleanup {
            model: "contributor-example".into(),
            ..Default::default()
        };
        assert!(needs_consent(&cfg));
        cfg.contributor_consent = consent_scope(&cfg);
        assert!(!needs_consent(&cfg));
        cfg.model.push_str("-new");
        assert!(needs_consent(&cfg));
        cfg.contributor_consent = consent_scope(&cfg);
        cfg.base_url = "https://other.example/v1".into();
        assert!(needs_consent(&cfg));
    }

    #[test]
    fn never_fallback_for_unclear_speech_or_bad_keys() {
        for e in [
            Failure::LocalDecode,
            Failure::LocalTimeout,
            Failure::Cancelled,
            Failure::InvalidKey,
            Failure::Denied,
        ] {
            assert!(!e.fallback("local", "online"));
            assert!(!e.fallback("online", "local"));
        }
        for error in [
            Failure::MissingModel,
            Failure::LocalSetup,
            Failure::NoMemory,
            Failure::UnsupportedLanguage,
        ] {
            assert!(error.fallback("local", "online"));
            assert!(!error.fallback("local", "none"));
            assert!(!error.fallback("local", ""));
        }
        assert!(Failure::NoMemory.retry_guidance().contains("smaller model"));
        assert!(Failure::Offline.fallback("online", "local"));
        assert!(!Failure::Offline.fallback("online", "none"));
    }
}
