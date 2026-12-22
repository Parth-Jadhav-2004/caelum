//! Profile compatibility with the desktop release, including its setup hashes.
use crate::config::Config;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Debug)]
pub struct Profile {
    pub config: PathBuf,
    pub settings: PathBuf,
    pub data: PathBuf,
    pub isolated: bool,
    pub input_wav: Option<PathBuf>,
    authorization: PathBuf,
}

impl Profile {
    pub fn open(isolated: Option<PathBuf>) -> Result<Self> {
        let profile = if let Some(root) = isolated {
            // Resolve the root once so a control command and the worker agree
            // even when one invocation used a relative --profile path.
            let root = std::path::absolute(root)?;
            let config = root.join("config");
            Self {
                settings: config.join("config.toml"),
                authorization: config.clone(),
                config,
                data: root.join("data"),
                isolated: true,
                input_wav: None,
            }
        } else {
            #[cfg(windows)]
            let (config, data) = (
                PathBuf::from(env::var_os("APPDATA").context("Roaming profile unavailable.")?)
                    .join("Caelum"),
                PathBuf::from(env::var_os("LOCALAPPDATA").context("Local profile unavailable.")?)
                    .join("Caelum"),
            );
            #[cfg(unix)]
            let (config, data) = {
                let home =
                    PathBuf::from(env::var_os("HOME").context("Home directory unavailable.")?);
                let xdg = |key, default: &str| {
                    env::var_os(key)
                        .map(PathBuf::from)
                        .filter(|p| p.is_absolute())
                        .unwrap_or_else(|| home.join(default))
                        .join("caelum")
                };
                (
                    xdg("XDG_CONFIG_HOME", ".config"),
                    xdg("XDG_DATA_HOME", ".local/share"),
                )
            };
            Self {
                settings: config.join("config.toml"),
                authorization: config.clone(),
                config,
                data,
                isolated: false,
                input_wav: None,
            }
        };
        for dir in [&profile.config, &profile.data] {
            private_dir(dir)?;
        }
        Ok(profile)
    }
    pub fn use_config(&mut self, path: &Path) -> Result<()> {
        let path = std::path::absolute(path)?;
        ensure!(path.file_name().is_some(), "Choose a settings file.");
        let dir = path.parent().context("Missing settings directory.")?;
        // A user-supplied file may be in a shared project. Keep settings private
        // without ever changing the permissions of an unrelated directory.
        if !dir.try_exists()? {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(dir)?;
        }
        let authorization = if path == self.config.join("config.toml") {
            self.config.clone()
        } else {
            self.config
                .join("custom-settings")
                .join(settings_namespace(&path))
        };
        private_dir(&authorization)?;
        self.settings = path;
        self.authorization = authorization;
        Ok(())
    }
    pub(crate) fn authorization(&self) -> &Path {
        &self.authorization
    }
    pub(crate) fn uses_custom_config(&self) -> bool {
        self.authorization != self.config
    }
    pub(crate) fn credentials_are_isolated(&self) -> bool {
        self.isolated || self.uses_custom_config()
    }
    fn read_settings(&self) -> Result<Option<Vec<u8>>> {
        read_limited(open_checked(&self.settings, true)?)
    }
    pub fn load(&self) -> Result<Config> {
        match self.read_settings()? {
            None => Ok(Config::default()),
            Some(bytes) => Config::parse(&decode_settings(&bytes)?),
        }
    }
    pub fn save(&self, cfg: &Config) -> Result<()> {
        cfg.validate()?;
        let text = toml::to_string_pretty(cfg)?;
        let persisted = Config::parse(&text)?;
        // Map equality alone ignores the order of competing dictionary rules.
        ensure!(
            persisted == *cfg
                && persisted
                    .cleanup
                    .replacements
                    .keys()
                    .eq(cfg.cleanup.replacements.keys()),
            "Settings did not round-trip."
        );
        let _ = open_checked(&self.settings, true)?;
        atomic_write(&self.settings, text.as_bytes())
    }
    #[cfg(any(feature = "desktop", test))]
    pub(crate) fn save_desktop_settings(
        &self,
        previous: &Config,
        next: &Config,
        progress: &Progress,
    ) -> Result<()> {
        self.save(next)?;
        if (!progress.complete || self.uses_custom_config())
            && let Err(error) = self.save_progress(progress, next)
        {
            self.save(previous).context(
                "Settings were saved, but setup could not be updated. Reload your settings.",
            )?;
            return Err(error);
        }
        Ok(())
    }
    pub fn reset_invalid(&self) -> Result<PathBuf> {
        let data = self.read_settings()?.context("Settings file is missing.")?;
        ensure!(
            decode_settings(&data)
                .and_then(|t| Config::parse(&t))
                .is_err(),
            "The settings are valid. Reload them instead."
        );
        let backup = self
            .config
            .join(format!("config.toml.{}.bak", uuid::Uuid::new_v4()));
        let mut tmp = NamedTempFile::new_in(&self.config)?;
        tmp.write_all(&data)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&backup)?;
        ensure!(
            read_private(&backup, false)?.as_deref() == Some(&data)
                && self.read_settings()?.as_deref() == Some(&data),
            "Settings changed during backup. Reload and try again."
        );
        // A completed local-only profile must never authorize the new
        // online defaults. Publish fresh setup state first, just as the
        // original reset flow does. Keep the verified backup on any error.
        let defaults = Config::default();
        self.save_progress(&Progress::default(), &defaults)
            .context("Could not reset setup checks. The original settings were kept.")?;
        ensure!(
            self.read_settings()?.as_deref() == Some(&data),
            "Settings changed during reset. Reload and try again."
        );
        self.save(&defaults)?;
        Ok(backup)
    }
    pub fn progress(&self, cfg: &Config) -> Result<Progress> {
        let Some(data) = read_private(&self.authorization.join("onboarding.json"), true)? else {
            return Ok(Progress::default());
        };
        let mut p: Progress = serde_json::from_slice(&data).unwrap_or_default();
        let matches = [None, Some(false), Some(true)]
            .into_iter()
            .any(|legacy| p.fingerprint == fingerprint(cfg, legacy));
        if p.complete && (!self.uses_custom_config() || matches) {
            p.stage = 4;
            return Ok(p);
        }
        p.stage = p.stage.min(3);
        if !matches {
            p = Progress::default();
        }
        Ok(p)
    }
    pub fn save_progress(&self, p: &Progress, cfg: &Config) -> Result<()> {
        let mut p = p.clone();
        p.fingerprint = if p.complete && !self.uses_custom_config() {
            String::new()
        } else {
            fingerprint(cfg, None)
        };
        write_private(
            &self.authorization.join("onboarding.json"),
            &serde_json::to_vec(&p)?,
        )
    }
}

fn settings_namespace(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(windows)]
    let bytes = {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str()
            .encode_wide()
            .flat_map(|unit| unit.to_le_bytes())
            .collect::<Vec<_>>()
    };
    #[cfg(not(any(unix, windows)))]
    let bytes = path.to_string_lossy().as_bytes().to_vec();
    crate::models::sha256_bytes(&bytes)
}

fn decode_settings(bytes: &[u8]) -> Result<String> {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(s.to_owned());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{
            CP_ACP, MB_ERR_INVALID_CHARS, MultiByteToWideChar,
        };
        let mut wide = vec![0u16; bytes.len()];
        // The buffer is at least one UTF-16 unit per input byte.
        let n = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                MB_ERR_INVALID_CHARS,
                bytes.as_ptr(),
                bytes.len() as i32,
                wide.as_mut_ptr(),
                wide.len() as i32,
            )
        };
        if n > 0 {
            return Ok(String::from_utf16(&wide[..n as usize])?);
        }
    }
    anyhow::bail!("Could not read the settings encoding.")
}

pub fn private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)?;
        let meta = dir.metadata()?;
        ensure!(
            meta.uid() == unsafe { libc::geteuid() },
            "Caelum needs a directory owned by you."
        );
        if meta.mode() & 0o777 != 0o700 {
            dir.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        fs::create_dir_all(path)?;
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_dir() && meta.file_attributes() & 0x400 == 0,
            "Choose a regular profile folder."
        );
    }
    Ok(())
}

pub fn open_private(path: &Path, repair: bool) -> Result<Option<File>> {
    private_dir(path.parent().context("Missing profile folder.")?)?;
    open_checked(path, repair)
}
fn open_checked(path: &Path, repair: bool) -> Result<Option<File>> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
        let _ = repair;
    }
    let file = match opts.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && !meta.is_symlink(),
        "A profile entry is not a regular file."
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        ensure!(
            meta.uid() == unsafe { libc::geteuid() } && meta.nlink() == 1,
            "A profile entry has incorrect ownership."
        );
        if meta.mode() & 0o777 != 0o600 {
            ensure!(
                repair && meta.mode() & 0o022 == 0,
                "Profile file permissions must be 600."
            );
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(Some(file))
}

pub fn read_private(path: &Path, repair: bool) -> Result<Option<Vec<u8>>> {
    read_limited(open_private(path, repair)?)
}
fn read_limited(file: Option<File>) -> Result<Option<Vec<u8>>> {
    let Some(file) = file else { return Ok(None) };
    let mut bytes = Vec::new();
    file.take(4_194_305).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 4_194_304, "Profile file exceeds 4 MiB.");
    Ok(Some(bytes))
}
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let _ = open_private(path, !path.ends_with("credentials.json"))?;
    atomic_write(path, bytes)
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().context("Missing profile directory.")?)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub stage: u8,
    pub complete: bool,
    pub checks: BTreeSet<String>,
    fingerprint: String,
}

impl Progress {
    pub fn checked(&mut self, step: &str) {
        self.checks.insert(step.into());
    }
    pub fn invalidate(&mut self, old: &Config, new: &Config) {
        if old.stt != new.stt || old.cleanup != new.cleanup {
            self.invalidate_provider();
        }
        if old.app.microphone != new.app.microphone || old.app.silence_dbfs != new.app.silence_dbfs
        {
            self.checks.remove("microphone");
            self.checks.remove("practice");
        }
        if old.app.hotkey != new.app.hotkey
            || old.app.backend != new.app.backend
            || old.app.recording_mode != new.app.recording_mode
        {
            self.checks.remove("shortcut");
        }
    }
    pub fn invalidate_provider(&mut self) {
        self.checks.remove("provider");
        self.checks.remove("practice");
    }
    pub fn finish(&mut self, cfg: &Config, skip: bool) -> Result<()> {
        ensure!(
            self.checks.contains("microphone"),
            "Check the microphone first."
        );
        ensure!(
            (skip && cfg.stt.engine == "local") || self.checks.contains("provider"),
            "Check the speech provider first."
        );
        ensure!(
            skip || self.checks.contains("practice"),
            "Finish or skip practice."
        );
        self.complete = true;
        self.stage = 4;
        Ok(())
    }
}

// Match json.dumps(sort_keys=True) used by older versions. Its whitespace
// and ASCII escapes are part of the persisted fingerprint.
pub(crate) fn python_json(value: &Value, compact: bool) -> String {
    let sep = if compact { "," } else { ", " };
    match value {
        Value::String(s) => {
            let mut out = String::new();
            for ch in serde_json::to_string(s).unwrap().chars() {
                if ch < '\u{7f}' {
                    out.push(ch)
                } else {
                    for unit in ch.encode_utf16(&mut [0; 2]) {
                        out.push_str(&format!("\\u{unit:04x}"));
                    }
                }
            }
            out
        }
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort();
            let entries = keys
                .into_iter()
                .map(|k| {
                    format!(
                        "{}{}{}",
                        python_json(&json!(k), compact),
                        if compact { ":" } else { ": " },
                        python_json(&map[k], compact)
                    )
                })
                .collect::<Vec<_>>();
            format!("{{{}}}", entries.join(sep))
        }
        Value::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(|v| python_json(v, compact))
                .collect::<Vec<_>>()
                .join(sep)
        ),
        _ => value.to_string(),
    }
}

fn fingerprint(cfg: &Config, legacy: Option<bool>) -> String {
    let mut value = json!({"app":cfg.app,"stt":cfg.stt,"cleanup":cfg.cleanup});
    if let Some(old) = legacy {
        value["app"]["reduced_motion"] = json!(old);
    }
    value["cleanup"]
        .as_object_mut()
        .unwrap()
        .remove("online_replacements");
    crate::models::sha256_bytes(python_json(&value, false).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dictionary_keeps_tie_breaks_across_load_preview_edit_and_save() {
        use crate::quality::replace;

        let root = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(root.path().into())).unwrap();
        // The Python writer uses an inline table. A native save may instead
        // write a [cleanup.replacements] table. Both must preserve key order.
        let toml = b"[cleanup]\nreplacements = { other = 'x', paris = 'First', Paris = 'Next', 'Paris today' = 'Longer' }";
        write_private(&p.settings, toml).unwrap();
        let mut cfg = p.load().unwrap();
        let rules = &mut cfg.cleanup.replacements;
        assert_eq!(
            replace("Book Paris now.", rules, Some("paris")),
            ("Book First now.".into(), 1)
        );
        assert_eq!(
            replace("Book Paris today.", rules, Some("Paris")),
            ("Book Longer.".into(), 0)
        );
        rules.insert("paris".into(), "Updated".into());
        rules.shift_remove("other");
        rules.shift_remove("Paris today");
        p.save(&cfg).unwrap();
        let mut rules = p.load().unwrap().cleanup.replacements;
        assert!(rules.keys().map(String::as_str).eq(["paris", "Paris"]));
        assert_eq!(
            replace("Book Paris today.", &rules, Some("Paris")),
            ("Book Updated today.".into(), 0)
        );
        rules.shift_remove("paris");
        rules.insert("paris".into(), "Last".into());
        assert_eq!(
            replace("Book PARIS today.", &rules, Some("Paris")),
            ("Book Next today.".into(), 1)
        );
    }
    #[test]
    fn matches_existing_python_setup_hashes() {
        let mut c = Config::default();
        c.app.hotkey = "CTRL + SUPER".into();
        c.stt.vocabulary = "café".into();
        assert_eq!(
            fingerprint(&c, None),
            "84f681e7177f5f105cabe27aaf6bc8b17e3dc38b6c00314be7022312aacf4bd5"
        );
        assert_eq!(
            fingerprint(&c, Some(false)),
            "ec4ea05fd7a11410c3092bf9982c2734078489bc4b493bada1c8ab468d42f18c"
        );
        assert_eq!(
            fingerprint(&c, Some(true)),
            "b5eebdf005b2d021d928877aadf9662d152940d5264c7756d90a4408648bc6b3"
        );
    }
    #[test]
    fn reset_backs_up_exact_invalid_bytes_and_refuses_valid_settings() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(dir.path().into())).unwrap();
        let bytes = b"[app]\nhotkey=42\n";
        let mut previous = Config::default();
        previous.stt.engine = "local".into();
        let mut complete = Progress {
            complete: true,
            stage: 4,
            ..Default::default()
        };
        complete.checked("practice");
        complete.checked("provider");
        p.save_progress(&complete, &previous).unwrap();
        write_private(&p.config.join("config.toml"), bytes).unwrap();
        assert!(p.load().is_err());
        let backup = p.reset_invalid().unwrap();
        assert_eq!(fs::read(backup).unwrap(), bytes);
        assert_eq!(p.load().unwrap(), Config::default());
        let progress = p.progress(&p.load().unwrap()).unwrap();
        assert!(!progress.complete && progress.stage == 0 && progress.checks.is_empty());
        assert!(p.reset_invalid().is_err());
    }
    #[test]
    fn reset_never_publishes_defaults_when_setup_state_cannot_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(dir.path().into())).unwrap();
        let broken = b"[stt\n";
        write_private(&p.settings, broken).unwrap();
        fs::create_dir(p.config.join("onboarding.json")).unwrap();
        assert!(p.reset_invalid().is_err());
        assert_eq!(fs::read(&p.settings).unwrap(), broken);
        assert!(
            fs::read_dir(&p.config).unwrap().flatten().any(|e| e
                .path()
                .extension()
                .is_some_and(|ext| ext == "bak")
                && fs::read(e.path()).unwrap() == broken)
        );
    }
    #[test]
    fn custom_file_round_trip_preserves_shared_parent_and_separate_credentials() {
        let root = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(Some(root.path().join("app"))).unwrap();
        let data = profile.data.clone();
        let authorization = profile.authorization.clone();
        let shared = root.path().join("project");
        fs::create_dir(&shared).unwrap();
        #[cfg(unix)]
        let before = fs::metadata(&shared).unwrap().permissions();
        profile.use_config(&shared.join("settings.toml")).unwrap();
        let mut cfg = Config::default();
        cfg.desktop.theme = "dark".into();
        profile.save(&cfg).unwrap();
        assert_eq!(profile.load().unwrap(), cfg);
        assert_eq!(profile.data, data);
        assert_ne!(profile.authorization, authorization);
        assert!(profile.credentials_are_isolated());
        assert!(!profile.config.join("config.toml").exists());
        assert!(shared.join("settings.toml").is_file());
        #[cfg(unix)]
        assert_eq!(fs::metadata(&shared).unwrap().permissions(), before);
    }
    #[test]
    fn custom_file_cannot_reuse_or_redirect_profile_authorization() {
        use crate::credentials;

        let root = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(Some(root.path().join("app"))).unwrap();
        let mut cfg = Config::default();
        let secret = uuid::Uuid::new_v4().to_string();
        credentials::save(&profile, &cfg.stt.key_env, &secret).unwrap();
        let complete = Progress {
            complete: true,
            stage: 4,
            ..Default::default()
        };
        profile.save_progress(&complete, &cfg).unwrap();

        profile
            .use_config(&root.path().join("shared/settings.toml"))
            .unwrap();
        assert!(
            credentials::lookup_for(&profile, &cfg.stt.key_env, &cfg.stt.base_url)
                .unwrap()
                .is_none()
        );
        assert!(!profile.progress(&cfg).unwrap().complete);

        cfg.stt.base_url = "https://trusted.example/v1".into();
        credentials::save_for(
            &profile,
            &cfg.stt.key_env,
            &secret,
            [cfg.stt.base_url.as_str()],
        )
        .unwrap();
        assert_eq!(
            credentials::lookup_for(&profile, &cfg.stt.key_env, "https://trusted.example/other")
                .unwrap()
                .unwrap()
                .as_str(),
            secret.as_str()
        );
        assert!(
            credentials::lookup_for(&profile, &cfg.stt.key_env, "http://127.0.0.1:8080/v1")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            credentials::storage_for(&profile, [(&cfg.stt.key_env, "http://127.0.0.1:8080/v1")]),
            [credentials::Storage::Missing]
        );

        profile.save_progress(&complete, &cfg).unwrap();
        assert!(profile.progress(&cfg).unwrap().complete);
        cfg.stt.base_url = "https://attacker.example/v1".into();
        assert!(!profile.progress(&cfg).unwrap().complete);
    }
    #[test]
    fn custom_setup_survives_desktop_edits_but_rejects_external_changes() {
        let root = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(Some(root.path().join("app"))).unwrap();
        profile
            .use_config(&root.path().join("shared.toml"))
            .unwrap();
        let previous = Config::default();
        let complete = Progress {
            complete: true,
            stage: 4,
            ..Default::default()
        };
        profile.save_progress(&complete, &previous).unwrap();
        let mut next = previous.clone();
        next.stt.vocabulary = "Caelum".into();
        profile
            .save_desktop_settings(&previous, &next, &complete)
            .unwrap();
        let mut saved = profile.load().unwrap();
        assert_eq!(saved.stt.vocabulary, "Caelum");
        assert!(profile.progress(&saved).unwrap().complete);

        saved.stt.base_url = "https://changed.example/v1".into();
        profile.save(&saved).unwrap();
        assert!(!profile.progress(&profile.load().unwrap()).unwrap().complete);
    }
    #[test]
    fn progress_does_not_carry_over_a_changed_device() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(dir.path().into())).unwrap();
        let mut cfg = Config::default();
        let mut progress = Progress {
            stage: 2,
            ..Default::default()
        };
        progress.checked("microphone");
        assert!(progress.finish(&cfg, true).is_err());
        p.save_progress(&progress, &cfg).unwrap();
        cfg.desktop.theme = "light".into();
        assert_eq!(p.progress(&cfg).unwrap().stage, 2);
        cfg.app.microphone = Some(crate::config::Microphone::Name("USB".into()));
        assert_eq!(p.progress(&cfg).unwrap().stage, 0);
    }
}
