//! Keep the existing key store names and deletion markers. Never use the
//! system keyring or environment from a disposable profile or custom settings.
use crate::profile::{Profile, read_private, write_private};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};
use zeroize::{Zeroize, Zeroizing};

static SERIAL: Mutex<()> = Mutex::new(());
type Records = BTreeMap<String, Record>;
#[derive(Default, Serialize, Deserialize)]
struct Record {
    storage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    keyring_copy: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    origins: BTreeSet<String>,
}
impl Drop for Record {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}
impl Record {
    fn new(storage: &str) -> Self {
        Self {
            storage: storage.into(),
            value: None,
            keyring_copy: false,
            origins: BTreeSet::new(),
        }
    }
    fn keyring(&self) -> bool {
        self.storage == "keyring" || self.keyring_copy
    }
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.as_bytes()[0].is_ascii_digit()
        && name
            .bytes()
            .all(|b| b == b'_' || b.is_ascii_uppercase() || b.is_ascii_digit())
}
fn records(p: &Profile) -> Result<Records> {
    let Some(bytes) = read_private(&p.authorization().join("credentials.json"), false)? else {
        return Ok(Records::new());
    };
    let bytes = Zeroizing::new(bytes);
    let data: Records =
        serde_json::from_slice(&bytes).context("Could not read saved credentials.")?;
    for r in data.values() {
        ensure!(
            matches!(r.storage.as_str(), "deleted" | "keyring")
                || matches!(r.storage.as_str(), "dpapi" | "file") && r.value.is_some(),
            "Invalid key storage record."
        );
    }
    #[cfg(windows)]
    let mut data = data;
    #[cfg(windows)]
    if data.values().any(|r| r.storage == "file") {
        persist(p, &mut data).context(
            "An older key is still unencrypted. Restore Windows data protection and write access.",
        )?;
    }
    Ok(data)
}
fn persist(p: &Profile, data: &mut Records) -> Result<()> {
    #[cfg(windows)]
    for r in data.values_mut().filter(|r| r.storage == "file") {
        let plain = Zeroizing::new(r.value.take().context("Missing credential.")?);
        r.value = Some(os::protect(&plain)?);
        r.storage = "dpapi".into();
    }
    let bytes = Zeroizing::new(serde_json::to_vec(data)?);
    write_private(&p.authorization().join("credentials.json"), &bytes)
}

// Earlier Linux launchers sourced a per-user environment file. Read a
// literal assignment to the requested name only. Never evaluate shell code
// or export a key to the renderer, decoders, or any child process.
#[cfg(any(unix, test))]
fn literal_assignment<'a>(source: &'a str, name: &str) -> Option<&'a str> {
    let value = source.lines().rev().find_map(|line| {
        let line = line.trim();
        let line = line
            .strip_prefix("export")
            .filter(|s| s.starts_with(char::is_whitespace))
            .map_or(line, str::trim_start);
        let (key, value) = line.split_once('=')?;
        (key == name).then_some(value)
    })?;
    let mut parts = value.split_whitespace();
    let raw = parts.next()?;
    if value.starts_with(char::is_whitespace) || parts.next().is_some_and(|p| !p.starts_with('#')) {
        return None;
    }
    let token = if let Some(inner) = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        if inner.contains('\'') {
            return None;
        }
        inner
    } else {
        let inner = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(raw);
        if inner.chars().any(|c| {
            matches!(
                c,
                '$' | '\\' | '\'' | '"' | '`' | ';' | '|' | '&' | '<' | '>' | '(' | ')'
            )
        }) {
            return None;
        }
        inner
    };
    (!token.is_empty() && !token.contains(char::is_control)).then_some(token)
}

fn environment(profile: &Profile, name: &str) -> Result<Option<String>> {
    if profile.credentials_are_isolated() {
        return Ok(None);
    }
    if let Ok(key) = std::env::var(name) {
        return Ok(Some(key));
    }
    #[cfg(unix)]
    if let Some(bytes) = read_private(&profile.config.join("environment"), false)? {
        let bytes = Zeroizing::new(bytes);
        let text = std::str::from_utf8(&bytes).context("Invalid environment file encoding.")?;
        return Ok(literal_assignment(text, name).map(str::to_owned));
    }
    Ok(None)
}

fn provider_origin(base_url: &str) -> Result<String> {
    Ok(crate::config::validate_url(base_url)?
        .origin()
        .ascii_serialization())
}

pub fn lookup_for(p: &Profile, name: &str, base_url: &str) -> Result<Option<Zeroizing<String>>> {
    ensure!(valid_name(name), "Invalid credential name.");
    let required_origin = if p.uses_custom_config() {
        Some(provider_origin(base_url)?)
    } else {
        None
    };
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut data = records(p)?;
    let key = match data.get_mut(name) {
        Some(r) => match r.storage.as_str() {
            "deleted" => None,
            _ if required_origin
                .as_ref()
                .is_some_and(|origin| !r.origins.contains(origin)) =>
            {
                None
            }
            "file" => r.value.take(),
            #[cfg(windows)]
            "dpapi" => Some(os::unprotect(
                r.value.as_deref().context("Missing protected key.")?,
            )?),
            "keyring" if !p.credentials_are_isolated() => os::get(name)?,
            _ => anyhow::bail!("Cannot access this credential in the current profile."),
        },
        None => environment(p, name)?,
    };
    Ok(key.filter(|s| !s.is_empty()).map(Zeroizing::new))
}
/// Storage metadata for the configured keys. No key material is sent to the UI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Storage {
    File,
    Dpapi,
    Keyring,
    Environment,
    Unavailable,
    #[default]
    Missing,
}
impl Storage {
    pub fn description(self) -> &'static str {
        match self {
            Self::File => "key saved in private file (not encrypted)",
            Self::Dpapi => "key encrypted for your Windows account (DPAPI)",
            Self::Keyring if cfg!(windows) => "key saved in Windows Credential Manager",
            Self::Keyring => "key saved in desktop keyring",
            Self::Environment => "key present in environment",
            Self::Unavailable if cfg!(windows) => {
                "saved key unavailable; check Windows credential protection and file permissions"
            }
            Self::Unavailable => "saved key unavailable; check credential file permissions",
            Self::Missing => "Add a key to get started",
        }
    }
    pub fn saved_notice(self) -> &'static str {
        match self {
            Self::File => "Key stored without encryption. Review Settings after setup.",
            Self::Dpapi => "Key encrypted for your Windows account (DPAPI).",
            other => other.description(),
        }
    }
}

fn storage_entry(p: &Profile, data: &Records, name: &str, base_url: &str) -> Storage {
    let required_origin = if p.uses_custom_config() {
        let Ok(origin) = provider_origin(base_url) else {
            return Storage::Missing;
        };
        Some(origin)
    } else {
        None
    };
    match data.get(name) {
        Some(r)
            if required_origin
                .as_ref()
                .is_some_and(|origin| !r.origins.contains(origin)) =>
        {
            Storage::Missing
        }
        Some(r) => match r.storage.as_str() {
            "file" => Storage::File,
            "dpapi" => Storage::Dpapi,
            "keyring" => Storage::Keyring,
            _ => Storage::Missing,
        },
        None if valid_name(name) => match environment(p, name) {
            Ok(Some(key)) => {
                drop(Zeroizing::new(key));
                Storage::Environment
            }
            Ok(None) => Storage::Missing,
            Err(_) => Storage::Unavailable,
        },
        None => Storage::Missing,
    }
}

pub fn storage_for<const N: usize>(p: &Profile, providers: [(&str, &str); N]) -> [Storage; N] {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(data) = records(p) else {
        return [Storage::Unavailable; N];
    };
    providers.map(|(name, base_url)| storage_entry(p, &data, name, base_url))
}

pub fn save_for<'a>(
    p: &Profile,
    name: &str,
    key: &str,
    base_urls: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let origins = base_urls
        .into_iter()
        .map(provider_origin)
        .collect::<Result<BTreeSet<_>>>()?;
    ensure!(
        valid_name(name),
        "Use uppercase letters, digits and underscores for key names."
    );
    ensure!(
        !key.is_empty() && !key.contains(char::is_whitespace) && !key.contains(char::is_control),
        "Enter a nonempty key without spaces or line breaks."
    );
    ensure!(
        !p.uses_custom_config() || !origins.is_empty(),
        "A custom settings credential needs a provider origin."
    );
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut data = records(p)?;
    let mut r = Record::new("keyring");
    r.origins = origins;
    if p.credentials_are_isolated() || !os::set(name, key) {
        r.keyring_copy = data.get(name).is_some_and(Record::keyring);
        r.storage = "file".into();
        r.value = Some(key.into());
    }
    data.insert(name.into(), r);
    persist(p, &mut data)
}
pub fn delete(p: &Profile, name: &str) -> Result<()> {
    ensure!(valid_name(name), "Invalid credential name.");
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut data = records(p)?;
    if !p.credentials_are_isolated() && data.get(name).is_some_and(Record::keyring) {
        ensure!(
            os::delete(name),
            "Unlock your keyring before deleting this key."
        );
    }
    data.insert(name.into(), Record::new("deleted"));
    persist(p, &mut data)
}

#[cfg(windows)]
mod os {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError, LocalFree},
        Security::{Credentials::*, Cryptography::*},
    };

    fn target(name: &str) -> Vec<u16> {
        format!("Caelum/{name}\0").encode_utf16().collect()
    }
    pub fn get(name: &str) -> Result<Option<String>> {
        let mut ptr = null_mut();
        // CredRead owns the returned structure until the matching CredFree.
        unsafe {
            if CredReadW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) == 0 {
                if GetLastError() == ERROR_NOT_FOUND {
                    return Ok(None);
                }
                anyhow::bail!("Windows Credential Manager is unavailable.")
            }
            let len = (*ptr).CredentialBlobSize as usize;
            let mut bytes = Zeroizing::new(vec![0u8; len]);
            if len > 0 {
                std::ptr::copy_nonoverlapping((*ptr).CredentialBlob, bytes.as_mut_ptr(), len);
            }
            CredFree(ptr.cast());
            ensure!(len.is_multiple_of(2), "Invalid stored credential.");
            let units = Zeroizing::new(
                bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect::<Vec<_>>(),
            );
            Ok(Some(
                String::from_utf16(&units).context("Could not decode saved key.")?,
            ))
        }
    }
    pub fn set(name: &str, secret: &str) -> bool {
        let mut name = target(name);
        let mut bytes = Zeroizing::new(secret.encode_utf16().collect::<Vec<_>>());
        let record = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            CredentialBlobSize: (2 * bytes.len()) as u32,
            CredentialBlob: bytes.as_mut_ptr().cast(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        unsafe { CredWriteW(&record, 0) != 0 }
    }
    pub fn delete(name: &str) -> bool {
        unsafe {
            CredDeleteW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0) != 0
                || GetLastError() == ERROR_NOT_FOUND
        }
    }
    fn dpapi(input: &[u8], encrypt: bool) -> Result<Vec<u8>> {
        let src = CRYPT_INTEGER_BLOB {
            cbData: input.len().try_into()?,
            pbData: input.as_ptr().cast_mut(),
        };
        let mut dst = CRYPT_INTEGER_BLOB::default();
        // Per-user DPAPI. Do not prompt or fall back to a plaintext key file.
        unsafe {
            let ok = if encrypt {
                CryptProtectData(
                    &src,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut dst,
                )
            } else {
                CryptUnprotectData(
                    &src,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut dst,
                )
            };
            ensure!(
                ok != 0 && !dst.pbData.is_null(),
                "Windows could not protect or unlock the key for this account."
            );
            let bytes = std::slice::from_raw_parts_mut(dst.pbData, dst.cbData as usize);
            let result = bytes.to_vec();
            bytes.zeroize();
            LocalFree(dst.pbData.cast());
            Ok(result)
        }
    }
    pub fn protect(value: &str) -> Result<String> {
        Ok(STANDARD.encode(dpapi(value.as_bytes(), true)?))
    }
    pub fn unprotect(value: &str) -> Result<String> {
        String::from_utf8(dpapi(&STANDARD.decode(value)?, false)?)
            .map_err(|_| anyhow::anyhow!("Could not unlock the saved key."))
    }
}

#[cfg(unix)]
mod os {
    use super::*;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    fn run(action: &str, name: &str, secret: Option<&str>) -> Result<Option<String>> {
        let mut cmd = Command::new("timeout");
        cmd.args(["8", "secret-tool", action]);
        if secret.is_some() {
            cmd.arg("--label=Caelum provider key");
        }
        let mut process = cmd
            .args(["application", "caelum", "credential", name])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        if let Some(key) = secret {
            process
                .stdin
                .take()
                .context("No keyring input.")?
                .write_all(key.as_bytes())?;
        }
        let result = process.wait_with_output()?;
        if !result.status.success() {
            return Ok(None);
        }
        Ok(Some(String::from_utf8(result.stdout)?.trim().into()))
    }
    pub fn get(name: &str) -> Result<Option<String>> {
        run("lookup", name, None)
    }
    pub fn set(name: &str, key: &str) -> bool {
        matches!(run("store", name, Some(key)), Ok(Some(_)))
    }
    pub fn delete(name: &str) -> bool {
        matches!(run("clear", name, None), Ok(Some(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ORIGIN: &str = "https://provider.example/v1";
    #[test]
    fn literal_keys_do_not_interpret_shell_or_expand_other_variables() {
        let key = "SERVICE_TEST";
        let data =
            "# SERVICE_TEST=ignored\nexport SERVICE_TEST=old\nSERVICE_TEST='a-b:c==' # note\n";
        assert_eq!(literal_assignment(data, key), Some("a-b:c=="));
        assert_eq!(
            literal_assignment("export SERVICE_TEST=\"value\"", key),
            Some("value")
        );
        for entry in [
            "SECRET=key",
            "SERVICE_TEST=$(command)",
            "SERVICE_TEST=$OTHER",
            "SERVICE_TEST=one;two",
            "SERVICE_TEST= spaced",
            "SERVICE_TEST=bad\nSERVICE_TEST=",
        ] {
            assert_eq!(literal_assignment(entry, key), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn environment_file_is_private_and_never_overrides_deletion() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut p = Profile::open(Some(dir.path().into()))?;
        let name = format!(
            "TEST_{}",
            uuid::Uuid::new_v4()
                .simple()
                .to_string()
                .to_ascii_uppercase()
        );
        write_private(
            &p.config.join("environment"),
            format!("{name}=local-value\n").as_bytes(),
        )?;
        assert!(lookup_for(&p, &name, ORIGIN)?.is_none());
        // Simulate an upgraded profile in this temporary directory. There
        // is no keyring record, so this cannot contact Secret Service.
        p.isolated = false;
        assert_eq!(
            lookup_for(&p, &name, ORIGIN)?.unwrap().as_str(),
            "local-value"
        );
        assert_eq!(
            storage_for(&p, [(name.as_str(), ORIGIN)]),
            [Storage::Environment]
        );
        delete(&p, &name)?;
        assert!(lookup_for(&p, &name, ORIGIN)?.is_none());
        Ok(())
    }

    #[test]
    fn custom_keys_require_origins_and_keep_providers_independent() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut p = Profile::open(Some(dir.path().into()))?;
        p.use_config(&dir.path().join("custom.toml"))?;
        let other = "https://other.example/v1";
        let secret = uuid::Uuid::new_v4().to_string();
        assert!(save_for(&p, "VOICE", &secret, []).is_err());
        save_for(&p, "VOICE", &secret, [ORIGIN])?;
        save_for(&p, "TEXT", &secret, [other])?;
        assert!(lookup_for(&p, "VOICE", other)?.is_none());
        assert!(lookup_for(&p, "TEXT", ORIGIN)?.is_none());
        assert!(lookup_for(&p, "VOICE", "https://provider.example:443/other")?.is_some());
        delete(&p, "VOICE")?;
        assert!(lookup_for(&p, "VOICE", ORIGIN)?.is_none());
        assert!(lookup_for(&p, "TEXT", other)?.is_some());
        Ok(())
    }

    #[test]
    fn isolated_keys_round_trip_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(dir.path().into())).unwrap();
        assert!(lookup_for(&p, "PATH", ORIGIN).unwrap().is_none());
        let ephemeral = uuid::Uuid::new_v4().to_string();
        save_for(&p, "PROVIDER_TEST", &ephemeral, [ORIGIN]).unwrap();
        assert_eq!(
            lookup_for(&p, "PROVIDER_TEST", ORIGIN)
                .unwrap()
                .unwrap()
                .as_str(),
            ephemeral
        );
        #[cfg(windows)]
        assert!(
            !std::fs::read_to_string(p.config.join("credentials.json"))
                .unwrap()
                .contains(&ephemeral)
        );
        let [stored, unused] =
            storage_for(&p, [("PROVIDER_TEST", ORIGIN), ("MISSING_TEST", ORIGIN)]);
        assert_eq!(unused, Storage::Missing);
        assert_eq!(
            stored,
            if cfg!(windows) {
                Storage::Dpapi
            } else {
                Storage::File
            }
        );
        assert_eq!(
            stored.saved_notice().contains("without encryption"),
            !cfg!(windows)
        );
        delete(&p, "PROVIDER_TEST").unwrap();
        assert_eq!(
            storage_for(&p, [("PROVIDER_TEST", ORIGIN)]),
            [Storage::Missing]
        );
        assert!(lookup_for(&p, "PROVIDER_TEST", ORIGIN).unwrap().is_none());
        assert!(save_for(&p, "bad name", &ephemeral, [ORIGIN]).is_err());
    }
}
