//! Verify the raw signed metadata at check, download and install time. The
//! desktop never accepts URLs, executable paths or shell arguments from it.
use crate::{
    models::{sha256, sha256_bytes},
    profile::{Profile, private_dir, write_private},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{
    Signature, VerifyingKey,
    pkcs8::{DecodePublicKey, EncodePublicKey},
};
use reqwest::{blocking::Client, redirect};
use semver::Version;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

const TRUST: &str = include_str!("../assets/update-trust.json");
const RELEASES: &str = "https://github.com/Parth-Jadhav-2004/caelum/releases";
const API: &str = "https://api.github.com/repos/Parth-Jadhav-2004/caelum/releases";
const LIMIT: u64 = 512 * 1024 * 1024;
const DAY: i64 = 86400;
const NIGHTLY: Option<&str> = option_env!("CAELUM_NIGHTLY_PUBLIC_KEY");
const BUILD: Option<&str> = option_env!("CAELUM_BUILD_ID");
const TARGET: Option<&str> = option_env!("CAELUM_RELEASE_TARGET");
#[derive(Deserialize)]
struct Trust {
    schema: u8,
    keys: Vec<Key>,
}
#[derive(Deserialize)]
struct Key {
    id: String,
    pem: String,
    not_before: i64,
    not_after: i64,
    revoked: bool,
}
#[derive(Deserialize)]
struct Bundle {
    schema: u8,
    signatures: Vec<Signed>,
}
#[derive(Deserialize)]
struct Signed {
    key_id: String,
    signature: String,
}
#[derive(Deserialize)]
struct Manifest {
    schema: u8,
    version: String,
    issued: i64,
    expires: i64,
    assets: BTreeMap<String, Asset>,
    #[serde(default)]
    build: String,
}
#[derive(Deserialize, Clone)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Clone)]
pub struct Update {
    pub version: String,
    pub asset: Asset,
    pub rollback: bool,
    raw: Vec<u8>,
    signature: Vec<u8>,
}

enum Resolution {
    Update(Update),
    Promoted,
    Current,
}

impl Resolution {
    fn update(self) -> Option<Update> {
        match self {
            Self::Update(update) => Some(update),
            Self::Promoted | Self::Current => None,
        }
    }
}
fn hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
fn key(pem: &str) -> Result<(String, VerifyingKey)> {
    let public = VerifyingKey::from_public_key_pem(pem)?;
    let id = sha256_bytes(public.to_public_key_der()?.as_bytes());
    Ok((id, public))
}
fn keys(now: i64, trust: &str) -> Result<Vec<(String, VerifyingKey)>> {
    let policy: Trust = serde_json::from_str(trust)?;
    ensure!(
        policy.schema == 1 && (1..=16).contains(&policy.keys.len()),
        "Unknown update trust policy."
    );
    let mut ids = BTreeSet::new();
    let mut allowed = Vec::new();
    for k in policy.keys {
        let pair = key(&k.pem)?;
        ensure!(
            pair.0 == k.id && ids.insert(k.id) && k.not_before < k.not_after,
            "Invalid update key identity or lifetime."
        );
        if !k.revoked && (k.not_before..k.not_after).contains(&now) {
            allowed.push(pair);
        }
    }
    ensure!(!allowed.is_empty(), "No currently trusted release key.");
    Ok(allowed)
}
fn version(text: &str) -> Result<Version> {
    let v = Version::parse(text)?;
    ensure!(
        v.build.is_empty()
            && (v.pre.is_empty()
                || v.pre
                    .as_str()
                    .strip_prefix("rc.")
                    .and_then(|s| s.parse::<u64>().ok())
                    .is_some_and(|n| n > 0)),
        "Invalid release version."
    );
    Ok(v)
}
fn verify(
    raw: &[u8],
    signature: &[u8],
    channel: &str,
    now: i64,
    trust: &str,
    nightly: Option<&str>,
) -> Result<Manifest> {
    ensure!(
        (1..=65536).contains(&raw.len()) && (1..=4096).contains(&signature.len()),
        "Invalid update size."
    );
    let manifest: Manifest = serde_json::from_slice(raw)?;
    ensure!(
        manifest.schema == 1 && matches!(channel, "stable" | "nightly"),
        "Unsupported update or channel."
    );
    let v = version(&manifest.version)?;
    let trusted = if !v.pre.is_empty() {
        ensure!(
            channel == "nightly",
            "Release candidates need the Nightly channel."
        );
        vec![key(
            nightly.context("This build has no Nightly verification key.")?
        )?]
    } else {
        keys(now, trust)?
    };
    let mut signatures = BTreeMap::new();
    if signature.len() != 64 {
        let bundle: Bundle = serde_json::from_slice(signature)?;
        ensure!(
            bundle.schema == 1 && (1..=4).contains(&bundle.signatures.len()),
            "Invalid signature bundle."
        );
        for item in bundle.signatures {
            let sig = Signature::from_slice(&STANDARD.decode(item.signature)?)?;
            ensure!(
                hex(&item.key_id) && signatures.insert(item.key_id, sig).is_none(),
                "Invalid or duplicate signing key."
            );
        }
    }
    let legacy = Signature::from_slice(signature).ok();
    ensure!(
        trusted.into_iter().any(|(id, key)| legacy
            .as_ref()
            .or_else(|| signatures.get(&id))
            .is_some_and(|s| key.verify_strict(raw, s).is_ok())),
        "Update signature verification failed."
    );
    ensure!(
        manifest.issued <= now.saturating_add(DAY)
            && now < manifest.expires
            && manifest.issued < manifest.expires
            && manifest.expires <= manifest.issued.saturating_add(90 * DAY),
        "Update metadata expired or is not yet valid. Check your clock."
    );
    Ok(manifest)
}
fn suffix(target: &str) -> Result<&'static str> {
    match target {
        "windows-x64" => Ok(".exe"),
        "ubuntu-24.04" | "ubuntu-26.04" | "debian-12" => Ok(".deb"),
        "arch" => Ok(".pkg.tar.zst"),
        "fedora-43" => Ok(".rpm"),
        _ => bail!("Unsupported update target."),
    }
}
fn compatible() -> Result<&'static str> {
    let target = TARGET.context(
        "This development build has no signed release channel. Use a new native build to update.",
    )?;
    let _ = suffix(target)?;
    ensure!(
        cfg!(target_arch = "x86_64"),
        "This system needs another installer."
    );
    #[cfg(windows)]
    ensure!(
        target == "windows-x64",
        "The update target does not match Windows."
    );
    #[cfg(target_os = "linux")]
    {
        let os = fs::read_to_string("/etc/os-release")?;
        let value = |name: &str| {
            os.lines()
                .find_map(|l| l.strip_prefix(name))
                .unwrap_or("")
                .trim_matches('"')
        };
        let id = value("ID=");
        let matches = if target == "arch" {
            matches!(id, "arch" | "omarchy")
        } else {
            target == format!("{id}-{}", value("VERSION_ID="))
        };
        ensure!(
            matches && std::env::current_exe()? == Path::new("/opt/caelum/bin/caelum"),
            "Use the system package manager for this installation."
        );
    }
    Ok(target)
}
pub fn supported() -> bool {
    compatible().is_ok()
}
fn validate(asset: &Asset, target: &str) -> Result<()> {
    let name = &asset.name;
    ensure!(
        (name.starts_with("caelum-") || name.starts_with("caelum_"))
            && name.len() <= 200
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && name.ends_with(suffix(target)?)
            && (1..=LIMIT).contains(&asset.size)
            && hex(&asset.sha256),
        "Invalid release package metadata."
    );
    Ok(())
}
fn build_version(base: &str, rc: Option<&str>) -> String {
    match rc {
        None | Some("") => base.to_owned(),
        Some(number) => format!("{base}-rc.{number}"),
    }
}

pub(crate) fn embedded_version() -> String {
    build_version(env!("CARGO_PKG_VERSION"), option_env!("CAELUM_RC_NUMBER"))
}

fn current() -> Result<Version> {
    version(&embedded_version())
}

fn same_build(old: &Version, new: &Version, build: Option<&str>, offered: &str) -> bool {
    build.is_some_and(|id| !id.is_empty() && id == offered)
        && (old.major, old.minor, old.patch) == (new.major, new.minor, new.patch)
}

fn is_upgrade(old: &Version, new: &Version, build: Option<&str>, offered: &str) -> bool {
    new > old && !same_build(old, new, build, offered)
}

fn is_promotion(old: &Version, new: &Version, build: Option<&str>, offered: &str) -> bool {
    !old.pre.is_empty() && new.pre.is_empty() && same_build(old, new, build, offered)
}

fn promotion_marker() -> Option<String> {
    let build = BUILD.filter(|id| !id.is_empty())?;
    Some(format!("{}\n{build}", embedded_version()))
}

#[cfg(feature = "desktop")]
pub(crate) fn display_version(profile: &Profile) -> String {
    // This local receipt only changes the label. Update decisions use the embedded version.
    if let Some(marker) = promotion_marker()
        && metadata(&profile.data.join("stable-promotion"), 256)
            .is_ok_and(|bytes| bytes == marker.as_bytes())
    {
        return env!("CARGO_PKG_VERSION").to_owned();
    }
    embedded_version()
}
fn stable_return(channel: &str, old: &Version, new: &Version) -> bool {
    channel == "stable" && !old.pre.is_empty() && new.pre.is_empty() && new < old
}

fn resolve(
    raw: Vec<u8>,
    signature: Vec<u8>,
    channel: &str,
    expected: Option<&str>,
) -> Result<Resolution> {
    let target = compatible()?;
    let mut manifest = verify(
        &raw,
        &signature,
        channel,
        chrono::Utc::now().timestamp(),
        TRUST,
        NIGHTLY,
    )?;
    ensure!(
        expected.is_none_or(|v| v == manifest.version),
        "The signed version differs from the selected release."
    );
    let old = current()?;
    let new = version(&manifest.version)?;
    let rollback = stable_return(channel, &old, &new);
    let promoted = is_promotion(&old, &new, BUILD, &manifest.build);
    if !promoted && !rollback && !is_upgrade(&old, &new, BUILD, &manifest.build) {
        return Ok(Resolution::Current);
    }
    let Some(asset) = manifest.assets.remove(target) else {
        return Ok(Resolution::Current);
    };
    validate(&asset, target)?;
    if promoted {
        return Ok(Resolution::Promoted);
    }
    Ok(Resolution::Update(Update {
        version: manifest.version,
        rollback,
        asset,
        raw,
        signature,
    }))
}
fn client(seconds: u64) -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .redirect(redirect::Policy::limited(6))
        .user_agent(concat!("Caelum/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(seconds))
        .build()?)
}
fn fetch(c: &Client, url: &str, limit: u64, optional: bool) -> Result<Option<Vec<u8>>> {
    let response = c
        .get(url)
        .send()
        .context("Could not reach the release service.")?;
    if optional && response.status() == 404 {
        return Ok(None);
    }
    let response = response.error_for_status()?;
    ensure!(
        response.content_length().is_none_or(|n| n <= limit),
        "Release data exceeds its limit."
    );
    let mut bytes = Vec::new();
    response.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= limit,
        "Invalid response size."
    );
    Ok(Some(bytes))
}
#[derive(Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    tag_name: String,
    assets: Vec<Published>,
}
#[derive(Deserialize)]
struct Published {
    name: String,
}
type Candidates = BTreeMap<Version, Option<BTreeSet<String>>>;
fn nightly(mut get: impl FnMut(&str, u64, bool) -> Result<Option<Vec<u8>>>) -> Result<Candidates> {
    let mut stable = None;
    let mut versions = BTreeMap::new();
    if let Some(bytes) = get(&format!("{API}/latest"), 256 * 1024, true)? {
        let release: Release = serde_json::from_slice(&bytes)?;
        let v = version(
            release
                .tag_name
                .strip_prefix('v')
                .context("Invalid release tag.")?,
        )?;
        ensure!(
            !release.draft && !release.prerelease && v.pre.is_empty(),
            "Expected a stable release."
        );
        stable = Some(v);
    }
    for page in 1..=5 {
        let batch: Vec<Release> = serde_json::from_slice(
            &get(
                &format!("{API}?per_page=20&page={page}"),
                1024 * 1024,
                false,
            )?
            .unwrap(),
        )?;
        ensure!(batch.len() <= 20, "Invalid release list.");
        let last = batch.len() < 20;
        for r in batch {
            if r.draft {
                continue;
            }
            let Some(v) = r.tag_name.strip_prefix('v').and_then(|t| version(t).ok()) else {
                continue;
            };
            if !r.prerelease && v.pre.is_empty() {
                stable = stable.max(Some(v));
            } else if r.prerelease && !v.pre.is_empty() {
                let names: BTreeSet<_> = r.assets.into_iter().map(|a| a.name).collect();
                if names.contains("update.json") && names.contains("update.json.sig") {
                    versions.insert(v, Some(names));
                }
            }
        }
        if last {
            break;
        }
    }
    if let Some(stable) = stable {
        versions.retain(|v, _| v > &stable);
        versions.insert(stable, None);
    }
    Ok(versions)
}
pub fn check(profile: &Profile, channel: &str) -> Result<Option<Update>> {
    compatible()?;
    ensure!(
        matches!(channel, "stable" | "nightly"),
        "Unknown update channel."
    );
    let c = client(30)?;
    let releases = if channel == "nightly" {
        let old = current()?;
        nightly(|url, limit, optional| fetch(&c, url, limit, optional))?
            .into_iter()
            .rev()
            .filter(|(v, _)| v > &old)
            .map(|(v, assets)| (Some(v), assets))
            .collect()
    } else {
        vec![(None, None)]
    };
    for (tag, assets) in releases {
        let root = match &tag {
            Some(v) => format!("{RELEASES}/download/v{v}"),
            None => format!("{RELEASES}/latest/download"),
        };
        let raw = fetch(&c, &format!("{root}/update.json"), 65536, false)?.unwrap();
        let mut sig = fetch(&c, &format!("{root}/update.json.sig"), 64, false)?.unwrap();
        ensure!(sig.len() == 64, "Invalid release signature length.");
        if assets.is_none()
            && let Some(bundle) = fetch(&c, &format!("{root}/update-signatures.json"), 4096, true)?
        {
            sig = bundle;
        }
        match resolve(raw, sig, channel, tag.map(|v| v.to_string()).as_deref())? {
            Resolution::Update(update)
                if assets
                    .as_ref()
                    .is_none_or(|a| a.contains(&update.asset.name)) =>
            {
                return Ok(Some(update));
            }
            Resolution::Promoted => {
                if let Some(marker) = promotion_marker() {
                    write_private(&profile.data.join("stable-promotion"), marker.as_bytes())?;
                }
                return Ok(None);
            }
            _ => {}
        }
    }
    Ok(None)
}

fn pending_path(profile: &Profile) -> PathBuf {
    profile.data.join("updates").join("pending")
}
fn package(path: &Path, asset: &Asset) -> Result<()> {
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_file() && info.len() == asset.size && sha256(path)? == asset.sha256,
        "Installer verification failed. Discard it and check again."
    );
    Ok(())
}
fn metadata(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_file() && info.len() <= limit,
        "Invalid pending update file."
    );
    let mut bytes = Vec::new();
    regular(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Pending metadata too large.");
    Ok(bytes)
}
fn regular(path: &Path) -> Result<File> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = opts.open(path)?;
    ensure!(f.metadata()?.is_file(), "Expected a regular update file.");
    Ok(f)
}
fn load(path: &Path, channel: &str, version: Option<&str>) -> Result<Option<Update>> {
    ensure!(path.symlink_metadata()?.is_dir(), "Invalid pending update.");
    Ok(resolve(
        metadata(&path.join("update.json"), 65536)?,
        metadata(&path.join("update.json.sig"), 4096)?,
        channel,
        version,
    )?
    .update())
}
#[cfg(any(windows, test))]
fn installed_build(
    running: &Version,
    build: Option<&str>,
    offered: &Version,
    expected: &str,
) -> bool {
    if expected.is_empty() {
        return running == offered;
    }
    build == Some(expected)
        && (running.major, running.minor, running.patch)
            == (offered.major, offered.minor, offered.patch)
        && (offered.pre.is_empty() || running == offered)
}

#[cfg(windows)]
fn archive_installed(path: &Path, channel: &str) -> Result<()> {
    let root = path.parent().context("Missing update directory.")?;
    private_dir(root)?;
    let manifest = verify(
        &metadata(&path.join("update.json"), 65536)?,
        &metadata(&path.join("update.json.sig"), 4096)?,
        channel,
        chrono::Utc::now().timestamp(),
        TRUST,
        NIGHTLY,
    )?;
    ensure!(
        installed_build(
            &current()?,
            BUILD,
            &version(&manifest.version)?,
            &manifest.build
        ),
        "The running build differs from the queued update. Check the installed version."
    );
    let asset = manifest
        .assets
        .get(compatible()?)
        .context("Missing Windows installer.")?;
    validate(asset, "windows-x64")?;
    package(&path.join(&asset.name), asset)?;
    rotate_installers(root, path)
}

// Never treat an archive as authority to install an older release. Keep the
// previous package even after the replacement starts successfully.
#[cfg(any(windows, test))]
fn rotate_installers(root: &Path, path: &Path) -> Result<()> {
    let installed = root.join("installed");
    let previous = root.join("previous");
    if installed.try_exists()? {
        private_dir(&installed)?;
        if previous.try_exists()? {
            private_dir(&previous)?;
            fs::remove_dir_all(&previous)?;
        }
        fs::rename(&installed, previous)?;
    }
    fs::rename(path, installed)?;
    Ok(())
}

pub fn pending(profile: &Profile, channel: &str) -> Result<Option<Update>> {
    let path = pending_path(profile);
    if !path.try_exists()? {
        return Ok(None);
    }
    // Inspect the queue under its original channel before applying the saved
    // preference. A queued RC would otherwise fail Stable verification and
    // prevent discovery. Older downloads have no channel marker.
    let marker = path.join("channel");
    ensure!(path.symlink_metadata()?.is_dir(), "Invalid pending update.");
    let queued_channel = if marker.try_exists()? {
        String::from_utf8(metadata(&marker, 16)?)?
    } else {
        let manifest: Manifest =
            serde_json::from_slice(&metadata(&path.join("update.json"), 65536)?)?;
        if version(&manifest.version)?.pre.is_empty() {
            "stable"
        } else {
            "nightly"
        }
        .to_owned()
    };
    let update = load(&path, &queued_channel, None)?;
    if queued_channel != channel {
        discard(profile)?;
        return Ok(None);
    }
    if let Some(update) = &update {
        package(&path.join(&update.asset.name), &update.asset)?;
    } else {
        #[cfg(windows)]
        if path.join("attempted").try_exists()? {
            archive_installed(&path, channel)?;
            return Ok(None);
        }
        discard(profile)?;
    }
    Ok(update)
}
pub fn discard(profile: &Profile) -> Result<()> {
    let path = pending_path(profile);
    if path.try_exists()? {
        ensure!(
            path.parent().unwrap().symlink_metadata()?.is_dir()
                && path.symlink_metadata()?.is_dir(),
            "Invalid update directory."
        );
        fs::remove_dir_all(path)?;
    }
    Ok(())
}
pub fn stage(profile: &Profile, channel: &str, update: &Update) -> Result<Update> {
    let (update, staged) = download(profile, channel, update)?;
    publish(profile, staged)?;
    Ok(update)
}

pub(crate) fn publish(profile: &Profile, staged: tempfile::TempDir) -> Result<()> {
    fs::rename(staged.path(), pending_path(profile))?;
    Ok(())
}

pub(crate) fn download(
    profile: &Profile,
    channel: &str,
    update: &Update,
) -> Result<(Update, tempfile::TempDir)> {
    let update = resolve(
        update.raw.clone(),
        update.signature.clone(),
        channel,
        Some(&update.version),
    )?
    .update()
    .context("This version is already installed.")?;
    let path = pending_path(profile);
    let root = path.parent().unwrap();
    private_dir(root)?;
    ensure!(!path.try_exists()?, "An installer is already queued.");
    let staged = tempfile::Builder::new()
        .prefix("download-")
        .tempdir_in(root)?;
    let asset = &update.asset;
    let dest = staged.path().join(&asset.name);
    let response = client(120)?
        .get(format!(
            "{RELEASES}/download/v{}/{}",
            update.version, asset.name
        ))
        .send()?
        .error_for_status()?;
    ensure!(
        response.content_length().is_none_or(|n| n == asset.size),
        "Wrong installer length."
    );
    let mut file = File::create_new(&dest)?;
    std::io::copy(&mut response.take(asset.size + 1), &mut file)?;
    file.sync_all()?;
    drop(file);
    package(&dest, asset)?;
    fs::write(staged.path().join("channel"), channel)?;
    fs::write(staged.path().join("update.json"), &update.raw)?;
    fs::write(staged.path().join("update.json.sig"), &update.signature)?;
    Ok((update, staged))
}
// NSIS inherits the absolute path and passes it through to the new process.
// Keep it out of NSIS strings, which have a fixed length and quoting rules.
#[cfg(windows)]
const RESTART_CONFIG: &str = "CAELUM_UPDATE_CONFIG";

#[cfg(windows)]
fn set_restart_config(command: &mut Command, profile: &Profile) -> Result<()> {
    command.env(RESTART_CONFIG, std::path::absolute(&profile.settings)?);
    Ok(())
}

#[cfg(windows)]
pub fn restart_config() -> Result<PathBuf> {
    std::env::var_os(RESTART_CONFIG)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .context("Missing settings path after update. Reopen Caelum with --config.")
}

#[cfg(windows)]
pub struct Installer {
    command: Command,
    attempted: PathBuf,
    _lock: File,
}

#[cfg(windows)]
impl Installer {
    pub fn launch(mut self) -> Result<()> {
        let attempted = self.attempted;
        // An interrupted attempt must require an explicit retry, even when
        // automatic installation is enabled.
        if !attempted.try_exists()? {
            File::create_new(attempted)?;
        }
        self.command
            .spawn()
            .context("Windows could not open the installer. It is still queued.")?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
pub type Installer = ();

pub fn apply(profile: &Profile, channel: &str, version: &str) -> Result<Installer> {
    ensure!(
        !profile.isolated,
        "Updates are disabled in isolated profiles."
    );
    let path = pending_path(profile);
    let update =
        load(&path, channel, Some(version))?.context("This version is already installed.")?;
    let file = path.join(&update.asset.name);
    package(&file, &update.asset)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Deny writes and replacement between the final hash and CreateProcess.
        let _lock = File::options().read(true).share_mode(1).open(&file)?;
        package(&file, &update.asset)?;
        use std::os::windows::process::CommandExt;
        let exe = std::env::current_exe()?;
        let dir = exe.parent().context("Missing installation directory.")?;
        ensure!(
            dir.join("caelum-native.install").is_file(),
            "Use the registered Windows installation to update."
        );
        // NSIS requires an unquoted /D as the final argument, including spaces.
        let mut destination = std::ffi::OsString::from("/D=");
        destination.push(dir);
        let mut command = Command::new(file);
        set_restart_config(&mut command, profile)?;
        command
            .arg("/S")
            .arg(format!("/UPDATEPID={}", std::process::id()))
            .raw_arg(destination)
            .current_dir(path.parent().unwrap())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(Installer {
            command,
            attempted: path.join("attempted"),
            _lock,
        })
    }
    #[cfg(target_os = "linux")]
    {
        let status = Command::new("/usr/bin/pkexec")
            .arg("/opt/caelum/bin/caelum")
            .arg("install-verified")
            .arg(path)
            .args([channel, version])
            .stdin(Stdio::null())
            .status()?;
        ensure!(
            status.success(),
            "Installation cancelled or unsuccessful. Try again from Settings."
        );
        discard(profile)
    }
}
#[cfg(target_os = "linux")]
pub fn install_verified(path: &Path, channel: &str, version: &str) -> Result<()> {
    // The elevated process uses only its compiled trust policy and a private,
    // freshly hashed copy. No caller-supplied command, path or URL is executed.
    ensure!(
        unsafe { libc::geteuid() } == 0,
        "Administrator authorization required."
    );
    let update =
        load(path, channel, Some(version))?.context("Refusing to reinstall an older build.")?;
    let work = tempfile::Builder::new()
        .prefix("caelum-")
        .tempdir_in("/tmp")?;
    let asset = &update.asset;
    let dest = work.path().join(&asset.name);
    std::io::copy(
        &mut regular(&path.join(&asset.name))?.take(asset.size + 1),
        &mut File::create_new(&dest)?,
    )?;
    package(&dest, asset)?;
    let reinstall = version.split('-').next() == current()?.to_string().split('-').next();
    let mut cmd = match suffix(compatible()?)? {
        ".deb" => {
            let mut c = Command::new("/usr/bin/apt-get");
            c.arg("install");
            if reinstall {
                c.arg("--reinstall");
            }
            if update.rollback {
                c.arg("--allow-downgrades");
            }
            c.arg("-y");
            c
        }
        ".rpm" => {
            let mut c = Command::new("/usr/bin/dnf");
            c.args([
                if reinstall {
                    "reinstall"
                } else if update.rollback {
                    "downgrade"
                } else {
                    "install"
                },
                "-y",
            ]);
            c
        }
        ".pkg.tar.zst" => {
            let mut c = Command::new("/usr/bin/pacman");
            c.args(["-U", "--noconfirm"]);
            c
        }
        _ => bail!("Unknown system package format."),
    };
    ensure!(
        cmd.arg("--")
            .arg(&dest)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LANG", "C.UTF-8")
            .current_dir("/")
            .stdin(Stdio::null())
            .status()?
            .success(),
        "Package installation failed. Check the system package manager."
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;
    fn release(tag: &str, prerelease: bool) -> serde_json::Value {
        json!({"tag_name":tag,"draft":false,"prerelease":prerelease,
            "assets":[{"name":"update.json"},{"name":"update.json.sig"}]})
    }

    #[test]
    fn nightly_filters_and_orders_candidates_across_pages() -> Result<()> {
        let mut draft = release("v0.7.0-rc.1", true);
        draft["draft"] = json!(true);
        let mut unsigned = release("v0.6.0-rc.3", true);
        unsigned["assets"] = json!([{"name":"update.json"}]);
        let mut first = vec![
            release("v0.6.0-rc.2", true),
            release("v0.5.0-rc.40", true),
            release("v0.9.0-rc.1", false),
            release("v0.7.0-rc.01", true),
            draft,
            unsigned,
        ];
        first.resize(20, release("v0.6.0-dev.1", true));
        let found = nightly(|url, limit, optional| {
            let page = match url.strip_prefix(API).unwrap() {
                "/latest" => {
                    assert!(optional);
                    assert_eq!(limit, 256 * 1024);
                    release("v0.5.0", false)
                }
                "?per_page=20&page=1" => json!(first),
                "?per_page=20&page=2" => json!([release("v0.6.0-rc.10", true)]),
                _ => panic!("Unexpected release request {url}"),
            };
            Ok(Some(serde_json::to_vec(&page)?))
        })?;
        assert_eq!(
            found
                .keys()
                .rev()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["0.6.0-rc.10", "0.6.0-rc.2", "0.5.0"]
        );
        Ok(())
    }

    #[test]
    fn nightly_discovers_stable_promotion_when_latest_is_missing() -> Result<()> {
        let found = nightly(|_, _, optional| {
            if optional {
                return Ok(None);
            }
            Ok(Some(serde_json::to_vec(&[
                release("v0.5.0-rc.10", true),
                release("v0.5.0", false),
            ])?))
        })?;
        assert_eq!(found, BTreeMap::from([(version("0.5.0")?, None)]));
        Ok(())
    }

    fn fixture(ver: &str) -> (String, String, Vec<u8>, Vec<u8>, Vec<u8>) {
        let signing = SigningKey::from_bytes(&[17; 32]);
        let pem = signing
            .verifying_key()
            .to_public_key_pem(Default::default())
            .unwrap();
        let (id, _) = key(&pem).unwrap();
        let trust=json!({"schema":1,"keys":[{"pem":pem,"id":id,"not_before":1,"not_after":1_000_000,"revoked":false}]}).to_string();
        let raw = json!({"schema":1,"version":ver,"issued":90000,"expires":100000,"assets":{}})
            .to_string()
            .into_bytes();
        let sig = signing.sign(&raw).to_bytes().to_vec();
        let bundle =
            json!({"schema":1,"signatures":[{"key_id":id,"signature":STANDARD.encode(&sig)}]})
                .to_string()
                .into_bytes();
        (trust, pem, raw, sig, bundle)
    }
    #[test]
    fn recovery_retains_only_the_last_two_applied_packages() -> Result<()> {
        let root = tempfile::tempdir()?;
        let pending = root.path().join("pending");
        for build in ["first", "second", "third"] {
            fs::create_dir(&pending)?;
            fs::write(pending.join("fixture"), build)?;
            rotate_installers(root.path(), &pending)?;
            assert!(!pending.exists());
        }
        assert_eq!(fs::read(root.path().join("installed/fixture"))?, b"third");
        assert_eq!(fs::read(root.path().join("previous/fixture"))?, b"second");
        assert_eq!(fs::read_dir(root.path())?.count(), 2);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn restart_keeps_config_across_working_directories() -> Result<()> {
        const CHILD: &str = "CAELUM_TEST_RESTART_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let mut profile = Profile::open(Some(std::env::current_dir()?))?;
            profile.use_config(&restart_config()?)?;
            assert_eq!(fs::read(profile.settings)?, b"custom settings");
            return Ok(());
        }

        let root = tempfile::tempdir_in(".")?;
        let mut profile = Profile::open(Some(root.path().to_owned()))?;
        let relative =
            Path::new(root.path().file_name().unwrap()).join("設定 folder/my config.toml");
        profile.use_config(&relative)?;
        fs::write(&profile.settings, b"custom settings")?;
        let mut child = Command::new(std::env::current_exe()?);
        set_restart_config(&mut child, &profile)?;
        let status = child
            .current_dir(&profile.data)
            .env(CHILD, "1")
            .args([
                "--exact",
                "updates::tests::restart_keeps_config_across_working_directories",
            ])
            .status()?;
        assert!(status.success());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn failed_launch_marks_the_attempt_and_keeps_the_queue() -> Result<()> {
        let root = tempfile::tempdir()?;
        let attempted = root.path().join("attempted");
        let queued = root.path().join("fixture");
        fs::write(&queued, b"verified fixture")?;
        for _ in 0..2 {
            let installer = Installer {
                command: Command::new(root.path().join("missing.exe")),
                attempted: attempted.clone(),
                _lock: File::open(&queued)?,
            };
            assert!(installer.launch().is_err());
            assert!(attempted.is_file());
            assert_eq!(fs::read(&queued)?, b"verified fixture");
        }
        Ok(())
    }

    #[test]
    fn installed_build_distinguishes_promotions_from_other_candidates() {
        let rc = version("1.2.3-rc.2").unwrap();
        let stable = version("1.2.3").unwrap();
        assert!(installed_build(&rc, Some("42"), &stable, "42"));
        assert!(!installed_build(&rc, Some("43"), &stable, "42"));
        assert!(!installed_build(&rc, None, &stable, ""));
        assert!(!installed_build(
            &rc,
            Some("42"),
            &version("1.2.4").unwrap(),
            "42"
        ));
        assert!(!installed_build(
            &rc,
            Some("42"),
            &version("1.2.3-rc.1").unwrap(),
            "42"
        ));
        assert!(installed_build(&stable, None, &stable, ""));
    }

    #[test]
    fn updater_uses_the_workflow_candidate_number() {
        let installed = current().unwrap();
        let rc = option_env!("CAELUM_RC_NUMBER").filter(|s| !s.is_empty());
        assert_eq!(installed.pre.as_str().strip_prefix("rc."), rc);
        assert_eq!(installed.to_string(), embedded_version());
    }

    #[test]
    fn nightly_can_return_to_stable_and_then_advance_again() {
        let rc = version("0.6.0-rc.2").unwrap();
        let stable = version("0.5.9").unwrap();
        assert!(stable_return("stable", &rc, &stable));
        assert!(!stable_return("nightly", &rc, &stable));
        assert!(!stable_return(
            "stable",
            &stable,
            &version("0.5.8").unwrap()
        ));
        assert!(!stable_return(
            "stable",
            &rc,
            &version("0.6.0-rc.1").unwrap()
        ));
        assert!(is_upgrade(&stable, &rc, Some("1.1"), "2.1"));
        assert!(!is_upgrade(&stable, &version("0.5.8").unwrap(), None, ""));
    }

    #[test]
    fn nightly_advances_within_the_package_version() {
        let old = version(&build_version("0.5.9", Some("7"))).unwrap();
        assert_eq!(old.to_string(), "0.5.9-rc.7");
        for (tag, expected) in [
            ("0.5.9-rc.6", false),
            ("0.5.9-rc.7", false),
            ("0.5.9-rc.8", true),
            ("0.5.9-rc.10", true),
            ("0.5.9", true),
        ] {
            assert_eq!(
                is_upgrade(&old, &version(tag).unwrap(), Some("1.1"), "2.1"),
                expected,
                "{tag}"
            );
        }
    }

    #[test]
    fn stable_promotion_skips_only_a_known_matching_build_in_the_same_series() {
        let old = version("0.5.9-rc.8").unwrap();
        let stable = version("0.5.9").unwrap();
        assert!(!is_upgrade(&old, &stable, Some("2.1"), "2.1"));
        assert!(is_promotion(&old, &stable, Some("2.1"), "2.1"));
        assert!(!is_promotion(&old, &stable, Some("2.1"), "3.1"));
        assert!(!is_promotion(&old, &stable, None, ""));
        assert!(!is_promotion(&old, &stable, Some(""), ""));
        assert!(!is_promotion(
            &old,
            &version("0.6.0").unwrap(),
            Some("2.1"),
            "2.1"
        ));
        assert!(!is_promotion(
            &old,
            &version("0.5.9-rc.9").unwrap(),
            Some("2.1"),
            "2.1"
        ));
        assert!(is_upgrade(&old, &stable, None, ""));
        assert!(is_upgrade(&old, &stable, Some(""), ""));
        assert!(is_upgrade(
            &old,
            &version("0.6.0").unwrap(),
            Some("2.1"),
            "2.1"
        ));
    }

    #[test]
    fn missing_or_empty_candidate_number_keeps_stable_ordering() {
        for rc in [None, Some("")] {
            let old = version(&build_version("0.5.9", rc)).unwrap();
            assert_eq!(old.to_string(), "0.5.9");
            assert!(!is_upgrade(&old, &version("0.5.9-rc.8").unwrap(), None, ""));
            assert!(is_upgrade(&old, &version("0.5.10-rc.1").unwrap(), None, ""));
        }
        for rc in ["0", "01", "bad"] {
            assert!(version(&build_version("0.5.9", Some(rc))).is_err());
        }
    }

    #[test]
    fn stable_signatures_require_valid_trust_clock_and_exact_bytes() {
        assert!(keys(90000, TRUST).is_ok());
        let (trust, _, mut raw, sig, bundle) = fixture("1.1.0");
        for bytes in [&sig, &bundle] {
            assert!(verify(&raw, bytes, "stable", 90000, &trust, None).is_ok());
            for now in [1, 100000, 1_000_001] {
                assert!(verify(&raw, bytes, "stable", now, &trust, None).is_err());
            }
            assert!(
                verify(
                    &raw,
                    bytes,
                    "stable",
                    90000,
                    &trust.replace("false", "true"),
                    None
                )
                .is_err()
            );
            assert!(verify(&raw, bytes, "stable", 90000, TRUST, None).is_err());
        }
        raw.push(b' ');
        assert!(verify(&raw, &bundle, "stable", 90000, &trust, None).is_err());
    }
    #[test]
    fn release_candidates_require_distinct_consent_and_key() {
        let (_, pem, raw, sig, _) = fixture("1.1.0-rc.2");
        assert!(verify(&raw, &sig, "nightly", 90000, TRUST, Some(&pem)).is_ok());
        assert!(verify(&raw, &sig, "stable", 90000, TRUST, Some(&pem)).is_err());
        assert!(verify(&raw, &sig, "nightly", 90000, TRUST, None).is_err());
        for ver in [
            "v1.2.0",
            "1.0.0-beta",
            "1.0.0-rc.0",
            "1.0.0+foo",
            "1.0.0-rc.1.foo",
        ] {
            assert!(version(ver).is_err());
        }
    }
    #[test]
    fn installer_name_size_and_hash_are_all_checked() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("caelum-1.exe");
        fs::write(&file, b"123").unwrap();
        let mut a = Asset {
            name: "caelum-1.exe".into(),
            size: 3,
            sha256: sha256(&file).unwrap(),
        };
        validate(&a, "windows-x64").unwrap();
        package(&file, &a).unwrap();
        for bytes in [b"12".as_slice(), b"124", b"1234"] {
            fs::write(&file, bytes).unwrap();
            assert!(package(&file, &a).is_err());
        }
        for name in [
            "caelum-../setup.exe",
            "caelum-name.msi",
            "caelum-:test.exe",
            "../caelum-test.exe",
        ] {
            a.name = name.into();
            assert!(validate(&a, "windows-x64").is_err());
        }
    }
}
