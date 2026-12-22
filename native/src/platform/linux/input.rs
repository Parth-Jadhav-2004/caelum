//! Bind delivery to the original focused AT-SPI editable object.
use super::{
    atspi::{self, Outcome, Probe},
    *,
};
use crate::session::{Delivery, Desktop, Destination, Media};
use serde_json::Value;
use std::{env, sync::mpsc};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};

// Preflight the entire string. Do not remap global keys, synthesize shortcuts,
// or send a partial prefix when the current keyboard cannot type a character.
fn key_plan(text: &str, first: u8, width: usize, symbols: &[u32]) -> Option<Vec<(u8, bool)>> {
    if width == 0 || !printable(text) {
        return None;
    }
    let keys = symbols
        .chunks_exact(width)
        .enumerate()
        .flat_map(|(index, row)| {
            row.iter()
                .take(2)
                .enumerate()
                .filter_map(move |(level, &sym)| {
                    // Decode both legacy and Unicode keysyms. Skip action keys
                    // and the keypad, whose output depends on Num Lock.
                    if (0xfe00..=0xffff).contains(&sym) {
                        return None;
                    }
                    let ch = xkeysym::Keysym::new(sym).key_char()?;
                    Some((ch, (index, level == 1)))
                })
        })
        .collect::<std::collections::HashMap<_, _>>();
    text.chars()
        .map(|ch| {
            let &(index, shift) = keys.get(&ch)?;
            Some((first.checked_add(u8::try_from(index).ok()?)?, shift))
        })
        .collect()
}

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
    // No reliable answer must still prevent capture and insertion.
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
    lookup: Option<thread::JoinHandle<Probe>>,
    focus: Probe,
}
impl Target {
    fn type_x11(&self, field: &atspi::Field, text: &str) -> Result<Delivery> {
        use x11rb::protocol::xproto::{
            EventMask, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, KeyButMask, KeyPressEvent,
        };
        let Surface::X11(xid) = self.window.surface else {
            return Ok(Delivery::Failed);
        };
        ensure!(self.window.pid.is_some(), "Unknown input owner.");
        let (c, _) = x11rb::connect(None)?;
        let first = c.setup().min_keycode;
        let count = c.setup().max_keycode - first + 1;
        let map = c.get_keyboard_mapping(first, count)?.reply()?;
        let Some(plan) = key_plan(text, first, map.keysyms_per_keycode.into(), &map.keysyms) else {
            return Ok(Delivery::Failed);
        };
        let root = c.query_tree(xid)?.reply()?.root;
        let terminal = self.window.terminal || matches!(self.focus, Probe::Keys(_, true));
        let Some(before) = atspi::caret(field, terminal) else {
            return Ok(Delivery::Failed);
        };
        if locked()
            || !self.window.current()
            || atspi::focused(self.window.pid) != self.focus
            || c.get_input_focus()?.reply()?.focus != xid
        {
            return Ok(Delivery::AwaitFocus);
        }
        // VTE's focus child selects no key events. A zero mask addresses the
        // creating client directly without propagating to a window ancestor.
        let added = i32::try_from(plan.len())?;
        for (detail, shift) in plan {
            for response_type in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
                let event = KeyPressEvent {
                    response_type,
                    detail,
                    root,
                    event: xid,
                    state: if shift {
                        KeyButMask::SHIFT
                    } else {
                        KeyButMask::default()
                    },
                    same_screen: true,
                    ..Default::default()
                };
                c.send_event(false, xid, EventMask::NO_EVENT, event)?
                    .ignore_error();
            }
        }
        c.flush()?;
        for _ in 0..5 {
            thread::sleep(Duration::from_millis(30));
            if atspi::caret(field, terminal)
                .is_some_and(|after| before.confirms_edit(&after, added))
            {
                return Ok(Delivery::Inserted);
            }
        }
        Ok(Delivery::Failed)
    }
}
impl Destination for Target {
    fn insert(&mut self, text: &str) -> Delivery {
        if let Some(lookup) = self.lookup.take() {
            self.focus = lookup.join().unwrap_or(Probe::Blocked);
        }
        let field = match &self.focus {
            Probe::Edit(field) => field,
            Probe::Keys(field, terminal) => {
                let Some(line) = insertion_text(text, true) else {
                    return Delivery::Failed;
                };
                if !terminal && !self.window.terminal && line != text {
                    return Delivery::Failed;
                }
                return self.type_x11(field, &line).unwrap_or(Delivery::Failed);
            }
            _ => return Delivery::Failed,
        };
        let Some(content) = insertion_text(text, self.window.terminal) else {
            return Delivery::Failed;
        };
        if !self.window.current() || atspi::focused(self.window.pid) != self.focus {
            return Delivery::AwaitFocus;
        }
        if locked() {
            return Delivery::Failed;
        }
        // focused(pid) matched the AT-SPI owner. Recheck both address and PID
        // if Chromium needs compositor evidence at dispatch time.
        match atspi::insert(field, &content, || {
            matches!(self.window.surface, Surface::Hyprland(_))
                && self.window.pid.is_some()
                && self.window.current()
        }) {
            Outcome::FocusLost => Delivery::AwaitFocus,
            outcome => Delivery::dispatched(outcome == Outcome::Inserted),
        }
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
        Some(Box::new(Target {
            window,
            lookup: Some(focus),
            focus: Probe::Unknown,
        }))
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
    fn keyboard_plan_decodes_legacy_and_unicode_layouts() {
        for map in [
            [0x06c1, 0x06e1, 0x07e1, 0x07c1, 0x20ac, 0],
            [
                0x01000430, 0x01000410, 0x010003b1, 0x01000391, 0x010020ac, 0,
            ],
        ] {
            assert_eq!(
                key_plan("аАαΑ€", 8, 2, &map),
                Some(vec![
                    (8, false),
                    (8, true),
                    (9, false),
                    (9, true),
                    (10, false)
                ])
            );
            assert!(key_plan("аα!", 8, 2, &map).is_none());
        }
        assert!(key_plan("1", 8, 2, &[0xffb1, 0]).is_none());
    }
    #[test]
    fn keyboard_plan_never_types_an_unsupported_prefix_or_control() {
        let map = [97, 65, 32, 0, 49, 33];
        assert_eq!(
            key_plan("Aa !", 8, 2, &map),
            Some(vec![(8, true), (8, false), (9, false), (10, true)])
        );
        for text in ["a\n", "a\t", "a\r", "ab", "a\u{1b}"] {
            assert!(key_plan(text, 8, 2, &map).is_none());
        }
    }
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
