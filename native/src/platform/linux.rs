//! Linux desktop adapters. The per-user socket accepts commands, shortcut
//! tokens and a compositor window address. Status never includes dictated text.
use super::*;
use anyhow::Context;
#[cfg(feature = "desktop")]
use std::{
    fs,
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::UnixListener,
    },
    path::Path,
};
use std::{
    io::{Read, Write},
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::PathBuf,
};
#[cfg(feature = "desktop")]
mod atspi;
#[cfg(feature = "desktop")]
mod bindings;
#[cfg(feature = "desktop")]
mod bus;
#[cfg(feature = "desktop")]
mod host;
#[cfg(feature = "desktop")]
mod input;
#[cfg(feature = "desktop")]
mod media;
#[cfg(feature = "desktop")]
mod status;
#[cfg(feature = "desktop")]
pub(crate) use status::Report;

#[cfg(feature = "desktop")]
pub use host::*;
#[cfg(feature = "desktop")]
pub use input::{copy, desktop, locked};

// Mesa's virtual Vulkan adapter can pass WGPU's configuration test yet
// present a black X11 window on a machine without a render node. Let WGPU
// pick OpenGL there. Preserve explicit driver choices and normal hardware.
#[cfg(feature = "desktop")]
pub fn prepare_graphics() -> Result<()> {
    use std::{env, os::unix::process::CommandExt, process::Command};
    if env::var_os("DISPLAY").is_none() || env::var_os("WAYLAND_DISPLAY").is_some() {
        return Ok(());
    }
    if env::var_os("VK_DRIVER_FILES").is_some() || env::var_os("VK_ICD_FILENAMES").is_some() {
        return Ok(());
    }
    let hardware = Path::new("/dev/dxg").exists()
        || Path::new("/dev/nvidiactl").exists()
        || fs::read_dir("/dev/dri").is_ok_and(|mut nodes| {
            nodes.any(|n| n.is_ok_and(|n| n.file_name().as_encoded_bytes().starts_with(b"renderD")))
        });
    if hardware {
        return Ok(());
    }
    // Keep the environment scoped to this invocation and its renderer.
    let error = Command::new(env::current_exe()?)
        .args(env::args_os().skip(1))
        .env("VK_DRIVER_FILES", "/dev/null")
        .env("VK_ICD_FILENAMES", "/dev/null")
        .exec();
    Err(error.into())
}

fn socket(p: &Profile) -> PathBuf {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        && dir.is_absolute()
        && dir.symlink_metadata().is_ok_and(|m| {
            m.is_dir() && m.mode() & 0o077 == 0 && m.uid() == unsafe { libc::geteuid() }
        })
    {
        let id = format!("{:x}", Sha256::digest(p.data.as_os_str().as_bytes()));
        return dir.join(format!("caelum-{}.sock", &id[..24]));
    }
    p.data.join("control.sock")
}

fn same_user(stream: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
    // The kernel obtains the credentials at connect time. Directory ownership
    // is checked separately so another user can't replace our socket.
    unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut len,
        ) == 0
            && len as usize == std::mem::size_of_val(&cred)
            && cred.uid == libc::geteuid()
    }
}
pub fn request(p: &Profile, verb: &str) -> Result<String> {
    ensure!(
        verb.len() <= 256 && !verb.contains(['\n', '\r', '\0']),
        "Invalid desktop command."
    );
    let mut stream = UnixStream::connect(socket(p)).context("Caelum is not running.")?;
    ensure!(
        same_user(&stream),
        "This Caelum session belongs to another user."
    );
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    stream.write_all(verb.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut answer = String::new();
    stream.take(65_537).read_to_string(&mut answer)?;
    ensure!(
        !answer.is_empty() && answer.len() <= 65_536 && answer != "invalid",
        "The desktop service rejected the command."
    );
    Ok(answer)
}
pub(super) fn signal(p: &Profile, verb: &str) -> bool {
    request(p, verb).is_ok()
}

#[cfg(feature = "desktop")]
struct Endpoint {
    listener: UnixListener,
    path: PathBuf,
}
#[cfg(feature = "desktop")]
impl Endpoint {
    fn new(p: &Profile) -> Result<Self> {
        let path = socket(p);
        if let Ok(meta) = path.symlink_metadata() {
            ensure!(
                meta.file_type().is_socket() && meta.uid() == unsafe { libc::geteuid() },
                "Unrecognized desktop socket."
            );
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, path })
    }
    fn accept(&self, mut dispatch: impl FnMut(&str) -> String) {
        for _ in 0..8 {
            let Ok((mut stream, _)) = self.listener.accept() else {
                return;
            };
            if !same_user(&stream)
                || stream
                    .set_read_timeout(Some(Duration::from_millis(80)))
                    .is_err()
            {
                continue;
            }
            let mut line = String::new();
            if (&stream).take(257).read_to_string(&mut line).is_ok()
                && line.len() <= 256
                && stream
                    .set_write_timeout(Some(Duration::from_millis(80)))
                    .is_ok()
            {
                let _ = stream.write_all(dispatch(&line).as_bytes());
            }
        }
    }
}
#[cfg(feature = "desktop")]
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(feature = "desktop")]
fn hyprland(backend: &str) -> bool {
    crate::config::resolve_backend(backend) == "hyprland"
}
pub(crate) fn installed(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|path| path.join(name).is_file()))
}
async fn timeout<T>(ms: u64, work: impl Future<Output = Result<T>>) -> Result<T> {
    smol::future::race(work, async move {
        smol::Timer::after(Duration::from_millis(ms)).await;
        bail!("Desktop request timed out.")
    })
    .await
}

#[cfg(feature = "desktop")]
fn command(name: &str, args: &[&str], stdin: Option<&[u8]>) -> Result<String> {
    smol::block_on(run_command(name, args, stdin))
}
pub(crate) async fn run_command(name: &str, args: &[&str], stdin: Option<&[u8]>) -> Result<String> {
    use smol::{
        io::{AsyncReadExt, AsyncWriteExt},
        process::{Command, Stdio},
    };
    // Clipboard helpers daemonize. Never let a child inherit a pipe we await,
    // and never expose the transcript as a command-line argument.
    timeout(1750, async {
        let mut child = Command::new(name)
            .args(args)
            .kill_on_drop(true)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(if stdin.is_none() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(bytes) = stdin {
            child
                .stdin
                .take()
                .context("No clipboard input.")?
                .write_all(bytes)
                .await?;
        }
        let mut result = String::new();
        if let Some(out) = child.stdout.take() {
            out.take(2_097_153).read_to_string(&mut result).await?;
        }
        ensure!(
            result.len() <= 2_097_152 && child.status().await?.success(),
            "Desktop request failed."
        );
        Ok(result.trim().into())
    })
    .await
}
#[cfg(feature = "desktop")]
fn hypr_json(name: &str) -> Result<serde_json::Value> {
    Ok(serde_json::from_str(&command(
        "hyprctl",
        &["-j", name],
        None,
    )?)?)
}

#[cfg(feature = "desktop")]
fn launcher_path(profile: &Profile, start: bool) -> Result<PathBuf> {
    ensure!(
        !profile.isolated,
        "Desktop shortcuts are disabled in isolated profiles."
    );
    if start {
        Ok(profile
            .config
            .parent()
            .context("No config directory.")?
            .join("autostart/caelum.desktop"))
    } else {
        Ok(profile
            .data
            .parent()
            .context("No data directory.")?
            .join("applications/io.caelum.Dictation.desktop"))
    }
}
#[cfg(feature = "desktop")]
pub fn autostart(p: &Profile) -> bool {
    launcher_path(p, true).is_ok_and(|path| path.is_file())
}
#[cfg(feature = "desktop")]
pub fn set_autostart(p: &Profile, enabled: bool) -> Result<()> {
    if enabled {
        write_launcher(p, true)
    } else {
        let target = launcher_path(p, true)?;
        if target.try_exists()? {
            fs::remove_file(target)?;
        }
        Ok(())
    }
}
#[cfg(feature = "desktop")]
pub fn install_launcher(p: &Profile) -> Result<()> {
    write_launcher(p, false)
}
#[cfg(feature = "desktop")]
fn quote_exe(path: &Path) -> Result<String> {
    let name = path
        .to_str()
        .context("Launcher paths must be valid UTF-8.")?;
    ensure!(
        !name.chars().any(char::is_control),
        "Invalid launcher path."
    );
    let mut out = String::from("\"");
    for c in name.chars() {
        match c {
            '%' => out.push('%'),
            '\\' => out.push_str("\\\\\\"),
            '"' | '$' | '`' => out.push_str("\\\\"),
            _ => {}
        }
        out.push(c);
    }
    out.push('"');
    Ok(out)
}
// current_exe() points inside an AppImage's temporary mount. A shortcut
// must instead start the outer image, which will remount it at next login.
#[cfg(feature = "desktop")]
fn persistent_exe(exe: &Path, mount: Option<PathBuf>, image: Option<PathBuf>) -> Result<PathBuf> {
    if let (Some(root), Some(image)) = (mount, image)
        && root.is_absolute()
        && root.join("opt/caelum/bin/caelum") == exe
    {
        ensure!(
            image.is_absolute() && image.is_file(),
            "Could not locate the installed AppImage."
        );
        return Ok(image);
    }
    Ok(exe.to_owned())
}

#[cfg(feature = "desktop")]
fn launcher_exe() -> Result<PathBuf> {
    persistent_exe(
        &std::env::current_exe()?,
        std::env::var_os("APPDIR").map(Into::into),
        std::env::var_os("APPIMAGE").map(Into::into),
    )
}

#[cfg(feature = "desktop")]
fn write_launcher(p: &Profile, start: bool) -> Result<()> {
    let target = launcher_path(p, start)?;
    let icon = p.data.join("caelum.svg");
    crate::profile::write_private(
        &icon,
        include_bytes!("../../../python/caelum/icons/hicolor/scalable/apps/caelum.svg"),
    )?;
    let icon = icon
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .context("Invalid icon path.")?
        .replace('\\', "\\\\");
    let exe = quote_exe(&launcher_exe()?)?;
    let args = if start { " --background" } else { "" };
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Caelum\nComment=Dictate into your focused editor with local or online speech recognition\nExec={exe}{args}\nIcon={icon}\nTerminal=false\nCategories=Utility;Accessibility;\nStartupWMClass=io.caelum.Dictation\n"
    );
    let dir = target.parent().context("Missing launcher directory.")?;
    // XDG config and data roots can be shared with other apps. Do not chmod them.
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(entry.as_bytes())?;
    tmp.persist(target)?;
    Ok(())
}

#[cfg(feature = "desktop")]
fn portal_shortcuts() -> bool {
    // Introspection never starts a registration or opens a permission prompt.
    smol::block_on(timeout(1750, async {
        let connection = zbus::Connection::session().await?;
        let xml: String = bus::call(
            &connection,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
            &(),
        )
        .await?;
        Ok(xml.contains("org.freedesktop.portal.GlobalShortcuts"))
    }))
    .unwrap_or(false)
}

#[cfg(feature = "desktop")]
pub fn diagnostics(
    cfg: &App,
    checks: &mut std::collections::BTreeMap<&'static str, bool>,
) -> serde_json::Value {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    checks.insert(
        "desktop_session",
        wayland || std::env::var_os("DISPLAY").is_some(),
    );
    checks.insert(
        "runtime_directory",
        std::env::var_os("XDG_RUNTIME_DIR").is_some(),
    );
    checks.insert(
        "clipboard",
        installed(if wayland { "wl-copy" } else { "xclip" }),
    );
    checks.insert("session_lock_feedback", input::lock_state().is_some());
    checks.insert("desktop_notifications", installed("notify-send"));
    let native = hyprland(&cfg.backend);
    let mut capabilities = serde_json::json!({
        "automatic_paste": native,
        "manual_recording": !native
    });
    if native {
        checks.insert("hyprctl", installed("hyprctl"));
        checks.insert(
            "hyprland_config_clean",
            command("hyprctl", &["configerrors"], None).is_ok_and(|s| s.is_empty()),
        );
        checks.insert("hotkey_available", bindings::inspect(&cfg.hotkey).is_ok());
        checks.insert(
            "hyprland_lua",
            hypr_json("status").is_ok_and(|s| s["configProvider"] == "lua"),
        );
    } else {
        capabilities["global_shortcuts_portal"] = serde_json::json!(portal_shortcuts());
        if !wayland {
            checks.insert("addressed_paste", installed("xdotool"));
        }
    }
    capabilities
}

#[cfg(all(test, feature = "desktop"))]
#[test]
fn launcher_uses_an_image_only_for_its_own_mount() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mount = temp.path().join(".mount");
    let file = temp.path().join("Caelum 100%.AppImage");
    fs::write(&file, b"stub")?;
    let mounted = mount.join("opt/caelum/bin/caelum");
    let normal = Path::new("/opt/caelum/bin/caelum");
    assert_eq!(
        persistent_exe(&mounted, Some(mount.clone()), Some(file.clone()))?,
        file
    );
    assert!(quote_exe(&file)?.contains("100%%"));
    assert_eq!(
        persistent_exe(normal, Some(mount.clone()), Some(file.clone()))?,
        normal
    );
    fs::remove_file(&file)?;
    assert!(persistent_exe(&mounted, Some(mount), Some(file)).is_err());
    Ok(())
}
