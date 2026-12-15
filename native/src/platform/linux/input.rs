//! Bind delivery to the input that had focus when recording started. Either
//! send to an exact AT-SPI object or recheck focus on both sides of a copy.
use super::{
    atspi::{self, Outcome, Probe},
    *,
};
use crate::session::{Desktop, Destination, Media};
use serde_json::Value;
use std::{env, sync::mpsc};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

pub(super) fn valid_address(address: &str) -> bool {
    address
        .strip_prefix("0x")
        .is_some_and(|s| !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn terminal(class: &str) -> bool {
    matches!(
        class
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "terminal"
            | "ghostty"
            | "kitty"
            | "alacritty"
            | "foot"
            | "footclient"
            | "wezterm"
            | "wezterm-gui"
            | "konsole"
            | "ptyxis"
            | "gnome-terminal-server"
            | "xterm"
            | "uxterm"
            | "xfce4-terminal"
            | "tilix"
    )
}
fn own_app(class: &str) -> bool {
    matches!(
        class.to_ascii_lowercase().as_str(),
        "caelum" | "io.caelum.dictation" | "caelum-desktop" | "caelum-indicator"
    )
}
fn wayland() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_some()
}

pub fn locked() -> bool {
    // No reliable answer must still prevent capture and paste.
    lock_state().unwrap_or(true)
}

pub(super) fn lock_state() -> Option<bool> {
    if hyprland("auto") && installed("omarchy-shell") {
        return match command("omarchy-shell", &["lock", "isLocked"], None)
            .ok()?
            .as_str()
        {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
    }
    let session = env::var("XDG_SESSION_ID")
        .ok()
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "auto".into());
    match command(
        "loginctl",
        &["show-session", &session, "-p", "LockedHint", "--value"],
        None,
    )
    .ok()?
    .as_str()
    {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn copy_result(text: &str) -> bool {
    if text.contains('\0') {
        return false;
    }
    if wayland() {
        command(
            "wl-copy",
            &["--type", "text/plain;charset=utf-8"],
            Some(text.as_bytes()),
        )
        .is_ok()
    } else if env::var_os("DISPLAY").is_some() {
        command("xclip", &["-selection", "clipboard"], Some(text.as_bytes())).is_ok()
    } else {
        false
    }
}
pub fn copy(text: &str) -> bool {
    !locked() && copy_result(text)
}

#[derive(Debug, PartialEq, Eq)]
enum Surface {
    Hyprland(String),
    X11(u32),
    Accessible,
}
#[derive(Debug, PartialEq, Eq)]
struct Window {
    surface: Surface,
    pid: Option<u32>,
    terminal: bool,
}
impl Window {
    fn hyprland(current: &Value, address: Option<&str>) -> Option<Self> {
        let focused = current.get("address")?.as_str()?;
        if !valid_address(focused) || address.is_some_and(|addr| addr != focused) {
            return None;
        }
        let pid = u32::try_from(current.get("pid")?.as_i64()?).ok()?;
        let class = current["class"].as_str().unwrap_or("");
        let initial = current["initialClass"].as_str().unwrap_or("");
        if pid == 0 || pid == std::process::id() || own_app(class) || own_app(initial) {
            return None;
        }
        let terminal = terminal(class)
            || terminal(initial)
            || current["tags"].as_array().is_some_and(|tags| {
                tags.iter().any(|v| {
                    v.as_str()
                        .is_some_and(|s| s.trim_end_matches('*') == "terminal")
                })
            });
        Some(Self {
            surface: Surface::Hyprland(focused.into()),
            pid: Some(pid),
            terminal,
        })
    }
    fn x11() -> Result<Self> {
        let (c, _) = x11rb::connect(None)?;
        let focus = c.get_input_focus()?.reply()?.focus;
        ensure!(focus > 1, "No focused editor.");
        let pid_atom = c.intern_atom(true, b"_NET_WM_PID")?.reply()?.atom;
        let mut xid = focus;
        let mut pid = None;
        let mut terminal_app = false;
        // A focused child often lacks both WM_CLASS and _NET_WM_PID.
        for _ in 0..32 {
            let class = c
                .get_property(false, xid, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 1024)?
                .reply()?;
            for name in class
                .value
                .split(|&b| b == 0)
                .filter_map(|s| std::str::from_utf8(s).ok())
            {
                ensure!(!own_app(name), "Caelum cannot dictate to itself.");
                terminal_app |= terminal(name);
            }
            if pid_atom != 0 && pid.is_none() {
                let process = c
                    .get_property(false, xid, pid_atom, AtomEnum::CARDINAL, 0, 1)?
                    .reply()?;
                pid = process
                    .value32()
                    .and_then(|mut v| v.next())
                    .filter(|&n| n > 0);
                ensure!(
                    pid != Some(std::process::id()),
                    "Caelum cannot dictate to itself."
                );
            }
            let tree = c.query_tree(xid)?.reply()?;
            if tree.parent == 0 || tree.parent == tree.root {
                break;
            }
            xid = tree.parent;
        }
        Ok(Self {
            surface: Surface::X11(focus),
            pid,
            terminal: terminal_app,
        })
    }
    fn current(&self) -> bool {
        match &self.surface {
            Surface::Hyprland(address) => {
                hypr_json("activewindow")
                    .ok()
                    .and_then(|w| Self::hyprland(&w, Some(address)))
                    .as_ref()
                    == Some(self)
            }
            Surface::X11(_) => Self::x11().ok().as_ref() == Some(self),
            Surface::Accessible => true,
        }
    }
}

struct Target {
    window: Window,
    focus: thread::JoinHandle<Probe>,
}
// Keep a single probe for an entire session, including a provider retry.
struct ReadyTarget {
    window: Window,
    focus: Probe,
}
impl ReadyTarget {
    fn current(&self) -> bool {
        self.focus != Probe::Blocked
            && !locked()
            && atspi::focused(self.window.pid) == self.focus
            && self.window.current()
    }
    fn send(&self, text: &str, allow_layout: bool) -> bool {
        if text.contains('\0') || !self.current() {
            return false;
        }
        let terminal = self.window.terminal || matches!(self.focus, Probe::Terminal(_));
        let content = paste_text(text, terminal, allow_layout);
        // Portable desktops prefer editing the exact object. Hyprland uses an
        // addressed paste, except when clipboard layout delivery is disabled.
        if !terminal
            && let Probe::Edit(field) = &self.focus
            && (!matches!(self.window.surface, Surface::Hyprland(_)) || content.is_none())
        {
            match atspi::insert(field, text) {
                Outcome::Inserted => {
                    if !locked() {
                        let _ = copy_result(text);
                    }
                    return true;
                }
                Outcome::Uncertain => return false,
                Outcome::Declined => {}
            }
        }
        let Some(content) = content else { return false };
        if matches!(self.window.surface, Surface::Accessible)
            || (self.focus == Probe::Unknown
                && matches!(self.window.surface, Surface::X11(_))
                && !terminal)
        {
            return false;
        }
        if !copy_result(&content) || !self.current() {
            return false;
        }
        match &self.window.surface {
            Surface::Hyprland(addr) => {
                let state = |which: &str| {
                    let mods = if terminal { "CTRL SHIFT" } else { "CTRL" };
                    let dispatch = format!(
                        "hl.dsp.send_key_state({{mods=\"{mods}\",key=\"V\",state=\"{which}\",window=\"address:{addr}\"}})"
                    );
                    command("hyprctl", &["dispatch", &dispatch], None)
                        .ok()
                        .as_deref()
                        == Some("ok")
                };
                let down = state("down");
                thread::sleep(Duration::from_millis(50));
                // Release even if the compositor failed to acknowledge key down.
                state("up") && down
            }
            Surface::X11(id) => {
                let chord = if terminal { "ctrl+shift+v" } else { "ctrl+v" };
                command(
                    "xdotool",
                    &["key", "--window", &id.to_string(), chord],
                    None,
                )
                .is_ok()
            }
            Surface::Accessible => false,
        }
    }
}
struct OneShot(std::cell::RefCell<Option<Target>>);
impl Destination for OneShot {
    fn insert(&self, text: &str, allow_layout: bool) -> bool {
        let Some(target) = self.0.borrow_mut().take() else {
            return false;
        };
        let Ok(focus) = target.focus.join() else {
            return false;
        };
        ReadyTarget {
            window: target.window,
            focus,
        }
        .send(text, allow_layout)
    }
}
struct Linux;
impl Desktop for Linux {
    fn locked(&self) -> bool {
        locked()
    }
    fn select(&self, backend: &str, address: Option<&str>) -> Option<Box<dyn Destination>> {
        let window = if hyprland(backend) {
            Window::hyprland(&hypr_json("activewindow").ok()?, address)?
        } else if !wayland() && env::var_os("DISPLAY").is_some() {
            Window::x11().ok()?
        } else {
            Window {
                surface: Surface::Accessible,
                pid: None,
                terminal: false,
            }
        };
        let pid = window.pid;
        let focus = thread::spawn(move || atspi::focused(pid));
        Some(Box::new(OneShot(std::cell::RefCell::new(Some(Target {
            window,
            focus,
        })))))
    }
    fn pause_media(&self) -> Option<Box<dyn Media>> {
        let (tx, rx) = mpsc::channel::<()>();
        thread::spawn(move || {
            let _guard = media::pause();
            let _ = rx.recv();
        });
        Some(Box::new(Resume { _lifetime: tx }))
    }
}
struct Resume {
    _lifetime: mpsc::Sender<()>,
}
impl Media for Resume {}
pub fn desktop() -> Box<dyn Desktop> {
    Box::new(Linux)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_address_pid_and_terminal_must_match() {
        let mut active =
            serde_json::json!({"address":"0xAF85","pid":377,"class":"com.mitchellh.ghostty"});
        let target = Window::hyprland(&active, Some("0xAF85")).unwrap();
        assert!(target.terminal);
        assert_eq!(Window::hyprland(&active, Some("0x8888")), None);
        active["pid"] = 378.into();
        assert_ne!(Some(target), Window::hyprland(&active, None));
        active["class"] = "io.caelum.Dictation".into();
        assert!(Window::hyprland(&active, None).is_none());
        for address in ["0x", "0xFF\\", "abc", "0x01;foo", "0x00'", "0x00\n"] {
            assert!(!valid_address(address));
        }
    }
}
