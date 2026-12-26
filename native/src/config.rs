use crate::quality::Rules;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Microphone {
    Id(i64),
    Name(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub app: App,
    pub stt: Speech,
    pub cleanup: Cleanup,
    pub desktop: Desktop,
}

pub fn resolve_backend(backend: &str) -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if backend == "hyprland"
        || backend == "auto"
            && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")
                .is_some_and(|value| !value.is_empty())
    {
        "hyprland"
    } else {
        "portable"
    }
}
pub fn default_hotkey(backend: &str) -> &'static str {
    if resolve_backend(backend) != "portable" {
        "CTRL + SUPER"
    } else {
        "SUPER + ALT + V"
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct App {
    pub backend: String,
    pub hotkey: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub alternate_hotkey: String,
    pub recording_mode: String,
    pub strategy: String,
    pub max_recording_seconds: u32,
    pub minimum_recording_ms: u32,
    pub retry_expiry_seconds: u32,
    pub high_contrast: bool,
    pub microphone: Option<Microphone>,
    pub silence_dbfs: f64,
}
impl Default for App {
    fn default() -> Self {
        Self {
            backend: "auto".into(),
            alternate_hotkey: String::new(),
            hotkey: default_hotkey("auto").into(),
            recording_mode: "hold".into(),
            strategy: "single".into(),
            max_recording_seconds: 180,
            minimum_recording_ms: 200,
            retry_expiry_seconds: 60,
            high_contrast: false,
            microphone: None,
            silence_dbfs: -60.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Speech {
    pub engine: String,
    pub local_model: String,
    pub local_threads: u32,
    pub fallback: String,
    pub local_device: String,
    pub local_idle_seconds: u32,
    pub local_timeout_seconds: f64,
    pub base_url: String,
    pub model: String,
    pub key_env: String,
    pub language: String,
    pub vocabulary: String,
    pub timeout_seconds: f64,
    pub chunk_seconds: f64,
    pub overlap_seconds: f64,
    pub concurrency: u32,
}
impl Speech {
    pub(crate) fn decoder_threads(&self) -> usize {
        match self.local_threads {
            0 => crate::models::logical_cores().saturating_sub(1).clamp(1, 4),
            n => n as usize,
        }
    }
}
impl Default for Speech {
    fn default() -> Self {
        Self {
            engine: "online".into(),
            local_model: "".into(),
            local_threads: 0,
            fallback: "none".into(),
            local_device: "auto".into(),
            local_idle_seconds: 300,
            local_timeout_seconds: 300.0,
            base_url: crate::online::GROQ.into(),
            model: "whisper-large-v3-turbo".into(),
            key_env: "GROQ_API_KEY".into(),
            language: "".into(),
            vocabulary: "".into(),
            timeout_seconds: 15.0,
            chunk_seconds: 7.0,
            overlap_seconds: 0.8,
            concurrency: 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cleanup {
    pub replacements: Rules,
    pub base_url: String,
    pub key_env: String,
    pub model: String,
    pub contributor_consent: String,
    pub reasoning_effort: String,
    pub timeout_seconds: f64,
    pub online_replacements: bool,
}
impl Default for Cleanup {
    fn default() -> Self {
        Self {
            replacements: Rules::new(),
            base_url: crate::online::GROQ.into(),
            key_env: "GROQ_API_KEY".into(),
            model: "openai/gpt-oss-20b".into(),
            contributor_consent: "".into(),
            reasoning_effort: "".into(),
            timeout_seconds: 1.8,
            online_replacements: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Desktop {
    pub history_enabled: bool,
    pub check_updates: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_install: bool,
    pub update_channel: String,
    pub theme: String,
    pub color_theme: String,
    pub sidebar_visible: bool,
    pub history_forever: bool,
    pub retention_days: u32,
    pub stt_usd_per_hour: f64,
}
impl Default for Desktop {
    fn default() -> Self {
        Self {
            history_enabled: true,
            check_updates: true,
            auto_install: false,
            update_channel: "stable".into(),
            theme: "dark".into(),
            color_theme: "caelum".into(),
            sidebar_visible: true,
            history_forever: true,
            retention_days: 30,
            stt_usd_per_hour: 0.0,
        }
    }
}

impl Config {
    pub fn parse(source: &str) -> Result<Self> {
        // A missing file gets fresh defaults. A missing cleanup model in a saved
        // profile deliberately means transcription only.
        let mut table: toml::Table = toml::from_str(source.trim_start_matches('\u{feff}'))
            .map_err(|_| anyhow::anyhow!("Settings contain invalid TOML."))?;
        for (section, retired) in [
            ("app", &["reduced_motion"][..]),
            ("desktop", &["auto_copy", "paste_formatted"]),
            ("stt", &["local_binary", "local_model_path"]),
            ("cleanup", &["style"]),
        ] {
            let section_table = table
                .entry(section)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .context("Expected a settings section.")?;
            for key in retired {
                section_table.remove(*key);
            }
            // Older profiles omitted this flag for the 30-day default.
            if section == "desktop" {
                section_table
                    .entry("history_forever")
                    .or_insert(false.into());
            }
            if section == "app" {
                let hotkey = default_hotkey(
                    section_table
                        .get("backend")
                        .and_then(toml::Value::as_str)
                        .unwrap_or("auto"),
                );
                section_table
                    .entry("hotkey")
                    .or_insert_with(|| hotkey.into());
            }
            if section == "cleanup" {
                section_table.entry("model").or_insert_with(|| "".into());
                let has_rules = section_table
                    .get("replacements")
                    .and_then(toml::Value::as_table)
                    .is_some_and(|t| !t.is_empty());
                section_table
                    .entry("online_replacements")
                    .or_insert_with(|| (!has_rules).into());
            }
        }
        let mut config: Self = table.try_into().map_err(|_| {
            anyhow::anyhow!("Unknown or invalid settings. Check field names and types.")
        })?;
        if config.stt.engine == "cloud" {
            config.stt.engine = "online".into();
        }
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        let Self {
            app: a,
            stt: s,
            cleanup: c,
            desktop: d,
        } = self;
        ensure!(
            matches!(s.engine.as_str(), "online" | "local"),
            "Choose Cloud or Local."
        );
        ensure!(
            matches!(s.fallback.as_str(), "none" | "online" | "local") && s.fallback != s.engine,
            "Choose the other speech engine for fallback."
        );
        ensure!(
            s.local_threads <= 256
                && s.local_idle_seconds <= 3600
                && (10.0..=1800.0).contains(&s.local_timeout_seconds),
            "Invalid local thread count, timeout or idle period."
        );
        ensure!(
            s.local_model.is_empty() || crate::models::find(&s.local_model).is_some(),
            "Choose a model from the catalog."
        );
        ensure!(
            matches!(s.local_device.as_str(), "auto" | "gpu" | "cpu"),
            "Choose Auto, GPU or CPU."
        );
        ensure!(
            c.replacements.len() <= 200
                && c.replacements.iter().all(|(k, v)| !k.trim().is_empty()
                    && k.chars().count() <= 200
                    && v.chars().count() <= 1000),
            "Use up to 200 nonempty phrases of 200 characters each and replacements of up to 1,000 characters."
        );
        ensure!(
            s.vocabulary.chars().count() <= 4000,
            "Vocabulary can contain up to 4,000 characters."
        );
        ensure!(
            matches!(a.backend.as_str(), "auto" | "portable" | "hyprland"),
            "Unknown desktop backend."
        );
        ensure!(
            matches!(d.update_channel.as_str(), "stable" | "nightly"),
            "Choose Stable or Nightly."
        );
        ensure!(
            matches!(d.theme.as_str(), "dark" | "light" | "system")
                && matches!(
                    d.color_theme.as_str(),
                    "t3-code"
                        | "t3-chat"
                        | "grove"
                        | "ocean"
                        | "ember"
                        | "iris"
                        | "caelum"
                        | "caelum-iris"
                        | "caelum-ochre"
                ),
            "Unknown appearance setting."
        );
        ensure!(
            (1..=3650).contains(&d.retention_days) && (0.0..=1000.0).contains(&d.stt_usd_per_hour),
            "Check history retention and hourly rate."
        );
        ensure!(
            matches!(a.recording_mode.as_str(), "hold" | "toggle")
                && matches!(a.strategy.as_str(), "single" | "chunked"),
            "Invalid recording mode or strategy."
        );
        ensure!(
            (1..=600).contains(&a.max_recording_seconds)
                && (100..=2000).contains(&a.minimum_recording_ms)
                && (1..=300).contains(&a.retry_expiry_seconds)
                && (-90.0..=-30.0).contains(&a.silence_dbfs),
            "Invalid recording, retry or silence limit."
        );
        ensure!(
            (2.0..=15.0).contains(&s.chunk_seconds)
                && (0.2..s.chunk_seconds / 2.).contains(&s.overlap_seconds),
            "Use 2–15 second chunks with at least 0.2 seconds of overlap, below half the chunk size."
        );
        ensure!(
            (1..=3).contains(&s.concurrency)
                && (1.0..=60.0).contains(&s.timeout_seconds)
                && (0.2..=10.0).contains(&c.timeout_seconds),
            "Check concurrency and provider timeouts."
        );
        ensure!(
            matches!(
                c.reasoning_effort.as_str(),
                "" | "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
            ),
            "Unknown reasoning effort."
        );
        let first = shortcut_parts(&a.hotkey)?;
        if !a.alternate_hotkey.is_empty() {
            let other = shortcut_parts(&a.alternate_hotkey)?;
            ensure!(
                first.iter().any(|key| !other.contains(key))
                    && other.iter().any(|key| !first.contains(key)),
                "Choose distinct shortcuts without overlapping key combinations."
            );
        }
        if s.engine == "online" || s.fallback == "online" {
            for url in [&s.base_url, &c.base_url] {
                validate_url(url)?;
            }
        }
        Ok(())
    }
}

pub fn validate_url(url: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(url).context("Enter a provider URL.")?;
    ensure!(
        url.scheme() == "https"
            || url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1")),
        "Provider URLs must use HTTPS except on localhost."
    );
    ensure!(
        url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Remove credentials, query strings and fragments from the provider URL."
    );
    Ok(url)
}

pub fn validate_shortcut(hotkey: &str) -> Result<()> {
    shortcut_parts(hotkey).map(|_| ())
}

fn shortcut_parts(hotkey: &str) -> Result<Vec<&str>> {
    let parts: Vec<_> = hotkey.split('+').map(str::trim).collect();
    ensure!(
        parts.len() >= 2 && parts.len() <= 5,
        "Choose at least one modifier and a second key."
    );
    for (i, key) in parts.iter().enumerate() {
        ensure!(
            !key.is_empty()
                && key
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'),
            "Use uppercase key names."
        );
        ensure!(
            i + 1 == parts.len() || matches!(*key, "CTRL" | "ALT" | "SHIFT" | "SUPER"),
            "Use Ctrl, Alt, Shift or Win as modifiers."
        );
        ensure!(!parts[..i].contains(key), "A shortcut cannot repeat a key.");
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_and_retention_defaults_preserve_existing_profiles() {
        let mut cfg = Config::default();
        assert!(cfg.desktop.history_forever && !cfg.desktop.auto_install);
        assert!(
            !Config::parse("[desktop]\nretention_days=7")
                .unwrap()
                .desktop
                .history_forever
        );
        cfg.app.hotkey = "CTRL + F7".into();
        cfg.app.alternate_hotkey = "CTRL + F8".into();
        cfg.desktop.auto_install = true;
        assert_eq!(Config::parse(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
        cfg.app.alternate_hotkey = "CTRL + F7".into();
        assert!(cfg.validate().is_err());
    }
    #[test]
    fn old_settings_keep_refinement_and_replacements_private() {
        let cfg=Config::parse("\u{feff}[app]\nreduced_motion=true\n[stt]\nengine='cloud'\nlocal_binary='ignored'\n[cleanup]\nstyle='old'\nreplacements={'sea lum'='Caelum'}\n[desktop]\nauto_copy=true\npaste_formatted=true").unwrap();
        assert!(!toml::to_string(&cfg).unwrap().contains("paste_formatted"));
        assert_eq!(cfg.stt.engine, "online");
        assert!(cfg.cleanup.model.is_empty());
        assert!(!cfg.cleanup.online_replacements);
        assert_ne!(cfg.cleanup.model, Config::default().cleanup.model);
        assert_eq!(Config::parse(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
    }
    #[test]
    fn appearance_and_recording_settings_survive_reopening() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = crate::profile::Profile::open(Some(dir.path().into()))?;
        let mut settings = Config::parse(
            "[app]\nhotkey='CTRL + SUPER'\nrecording_mode='toggle'\n[cleanup]\nreplacements={'sea lum'='Caelum'}",
        )?;
        assert!(!settings.cleanup.online_replacements);
        settings.cleanup.online_replacements = true;
        for palette in [
            "caelum",
            "grove",
            "ocean",
            "ember",
            "iris",
            "t3-code",
            "t3-chat",
            "caelum-iris",
            "caelum-ochre",
        ] {
            for theme in ["system", "light", "dark"] {
                settings.desktop.color_theme = palette.into();
                settings.desktop.theme = theme.into();
                settings.validate()?;
            }
        }
        // Exercise persistence once with non-default settings.
        profile.save(&settings)?;
        assert_eq!(profile.load()?, settings);
        let before = std::fs::read(&profile.settings)?;
        settings.app.recording_mode = "invalid".into();
        assert!(profile.save(&settings).is_err());
        assert_eq!(std::fs::read(&profile.settings)?, before);
        Ok(())
    }

    #[test]
    fn rejects_unknown_invalid_and_unsafe_settings() {
        for invalid in [
            "app=1",
            "stt=[]",
            "cleanup=false",
            "desktop='dark'",
            "[app]\nstrategy='magic'",
            "[app]\nrecording_mode='magic'",
            "[stt]\nconcurrency=50",
            "[stt]\noverlap_seconds=10",
            "[cleanup]\nbase_url='http://untrusted.example/api'",
            "[app]\nhotkey='V; rm'",
            "[app]\nmax_recording_seconds='120'",
            "[app]\nhigh_contrast=1",
            "[app]\nhotkey='SUPER + CTRL + SUPER'",
            "[desktop]\ncolor_theme='unknown'",
            "[unknown]",
            "[app]\nunknown=1",
            "[stt]\nconcurrency=0",
            "[app]\nhotkey='CTRL + CTRL'",
            "[app]\nhotkey='CTRL + ALT'\nalternate_hotkey='ALT + CTRL'",
            "[app]\nhotkey='CTRL + F7'\nalternate_hotkey='SHIFT + CTRL + F7'",
            "[app]\nhotkey='SHIFT + CTRL + F7'\nalternate_hotkey='CTRL + F7'",
            "[stt]\nbase_url='http://example.org'",
            "[stt]\nbase_url='https://key@example.org'",
            "[desktop]\nstt_usd_per_hour=nan",
            "[cleanup]\nonline_replacements='false'",
        ] {
            assert!(Config::parse(invalid).is_err(), "{invalid}");
        }
        Config::parse(include_str!("../../config.example.toml")).unwrap();
    }
}
