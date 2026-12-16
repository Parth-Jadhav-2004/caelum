//! Narrow interface to the user's desktop. The recording engine only sees a
//! one-shot destination, a media guard and session lock status.
#[cfg(any(windows, feature = "desktop"))]
use crate::session::{Control, Inbox};
use crate::{
    config::App,
    profile::Profile,
    session::{Action, Kind, Phase},
};
use anyhow::{Result, bail, ensure};
use std::{fs::File, thread, time::Duration};

mod tray;
pub use tray::{Mark, TrayState};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[derive(Clone)]
pub enum System {
    Configure(App),
    Status(Phase, Kind),
    Tray(TrayState),
    Shutdown,
    #[cfg(target_os = "linux")]
    Outcome(&'static str),
}
pub struct Host {
    #[cfg(all(target_os = "linux", feature = "desktop"))]
    pub(crate) report: linux::Report,
    pub(crate) tx: async_channel::Sender<System>,
    pub(crate) thread: Option<thread::JoinHandle<()>>,
}
impl Host {
    fn send(&self, command: System) {
        if self.tx.try_send(command).is_ok() {
            #[cfg(windows)]
            windows::wake();
        }
    }
    #[cfg(target_os = "linux")]
    pub fn outcome(&self, text: &'static str) {
        self.send(System::Outcome(text));
    }
    pub fn configure(&self, app: &App) {
        self.send(System::Configure(app.clone()));
    }
    pub fn tray(&self, state: TrayState) {
        self.send(System::Tray(state));
    }
    pub fn status(&self, phase: Phase, kind: Kind) {
        self.send(System::Status(phase, kind));
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.send(System::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// The Windows message carries an integer. Use the same bounded token
// representation for both platforms, reserving zero for untagged commands.
pub(crate) fn token_id(token: &str) -> Option<u64> {
    use sha2::{Digest, Sha256};
    if token.is_empty()
        || token.len() > 80
        || token.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let digest = Sha256::digest(token.as_bytes());
    Some(u64::from_le_bytes(digest[..8].try_into().ok()?).max(1))
}
#[cfg(any(windows, feature = "desktop"))]
fn named_action(verb: &str, token: u64) -> Option<Action> {
    match verb {
        "start" => Some(Action::StartToken(token, None)),
        "stop" => Some(Action::StopToken(token)),
        "cancel" => Some(Action::CancelToken(token)),
        _ => None,
    }
}
pub fn action(verb: &str) -> Option<Action> {
    Some(match verb {
        "app" | "open" => Action::Open,
        "settings" => Action::Settings,
        "start" => Action::Start,
        "stop" => Action::Finish,
        "toggle" => Action::Toggle,
        "cancel" => Action::Cancel,
        "pause" => Action::Pause,
        "resume" => Action::Resume,
        "retry" => Action::Retry,
        "quit" | "shutdown" => Action::Quit,
        "press" => Action::Press,
        "release" => Action::Release,
        "reload" => Action::Reload,
        _ => return None,
    })
}
pub fn instance(profile: &Profile, verb: &str) -> Result<Option<File>> {
    let lock = profile.data.join("native.lock");
    let mut opts = File::options();
    opts.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(lock)?;
    ensure!(file.metadata()?.is_file(), "Invalid application lock.");
    match file.try_lock() {
        Ok(()) => {
            ensure!(
                matches!(verb, "app" | "open" | "serve" | "--background"),
                "Caelum is not running."
            );
            Ok(Some(file))
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            if !matches!(verb, "--background" | "serve") {
                for _ in 0..20 {
                    if signal(profile, if verb == "shutdown" { "quit" } else { verb }) {
                        return Ok(None);
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                bail!("The running Caelum session did not respond.");
            }
            Ok(None)
        }
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}
#[cfg(any(windows, feature = "desktop", test))]
fn printable(text: &str) -> bool {
    !text.is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}
#[cfg(any(windows, feature = "desktop", test))]
fn paste_text(text: &str, terminal: bool, allow_layout: bool) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let lines = text.replace("\r\n", "\n");
    if !printable(text)
        && !(allow_layout
            && lines.contains(['\n', '\t'])
            && printable(&lines.replace(['\n', '\t'], " ")))
    {
        return None;
    }
    if terminal {
        let line = lines.replace(
            [
                '\r', '\n', '\t', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}',
                '\u{2028}', '\u{2029}',
            ],
            " ",
        );
        printable(&line).then_some(line)
    } else {
        Some(text.to_owned())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn control_tokens_are_stable_bounded_and_single_arguments() {
        let id = token_id("gesture-1").unwrap();
        assert_ne!(id, 0);
        assert_eq!(id, token_id("gesture-1").unwrap());
        assert_ne!(id, token_id("gesture-2").unwrap());
        for token in ["", "alpha beta", "abc\tcancel", "abc\n", &"x".repeat(81)] {
            assert!(token_id(token).is_none());
        }
    }
    #[test]
    fn preserve_lists_only_in_editors_and_never_forward_controls() {
        let s = "Intro\r\n1. One\n2. Two\tend";
        assert_eq!(paste_text(s, false, true).as_deref(), Some(s));
        assert_eq!(
            paste_text(s, true, true).as_deref(),
            Some("Intro 1. One 2. Two end")
        );
        assert_eq!(paste_text(s, false, false), None);
        for bad in ["\u{1b}", "a\0b", "a\n\u{7}", "a\u{7f}b", "x\r"] {
            assert!(paste_text(bad, true, true).is_none());
            assert!(paste_text(bad, false, true).is_none());
        }
    }
}
