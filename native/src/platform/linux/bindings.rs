//! Session-scoped global shortcuts. Hyprland calls back with a monotonic
//! gesture token. Portable desktops decide the final binding via the portal.
use super::*;
use crate::session::Event;
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut, Shortcut};
use smol::{future::race, stream::StreamExt};
use std::fmt::Write as _;
use std::pin::pin;

fn modifier(name: &str) -> Option<(u64, &'static str)> {
    Some(match name {
        "SUPER" => (64, "Super"),
        "ALT" => (8, "Alt"),
        "CTRL" => (4, "Control"),
        "SHIFT" => (1, "Shift"),
        _ => return None,
    })
}

fn trigger(hotkey: &str) -> Option<String> {
    let parts = hotkey.split('+').map(str::trim).collect::<Vec<_>>();
    if modifier(parts.last()?).is_some() {
        return None;
    }
    Some(
        parts
            .into_iter()
            .map(|s| if s == "SUPER" { "LOGO" } else { s })
            .collect::<Vec<_>>()
            .join("+"),
    )
}

struct Key {
    chord: String,
    key: String,
    mask: u64,
    modifier_only: bool,
}
fn keys(hotkey: &str) -> Result<Vec<Key>> {
    crate::config::validate_shortcut(hotkey)?;
    let pieces = hotkey.split('+').map(str::trim).collect::<Vec<_>>();
    let mask = pieces
        .iter()
        .filter_map(|s| modifier(s))
        .fold(0, |bits, (bit, _)| bits | bit);
    let last = pieces[pieces.len() - 1];
    if modifier(last).is_none() {
        return Ok(vec![Key {
            chord: pieces.join(" + "),
            key: last.into(),
            mask,
            modifier_only: false,
        }]);
    }
    let mut starts = Vec::new();
    for &piece in &pieces {
        let (bit, name) = modifier(piece).context("Unknown shortcut modifier.")?;
        for side in ["L", "R"] {
            let key = format!("{name}_{side}");
            let chord = pieces
                .iter()
                .copied()
                .filter(|&p| p != piece)
                .chain([key.as_str()])
                .collect::<Vec<_>>()
                .join(" + ");
            starts.push(Key {
                chord,
                key,
                mask: mask & !bit,
                modifier_only: true,
            });
        }
    }
    Ok(starts)
}
// A read-only check can see this process's current registration. Installation
// still treats any occupied combination as a conflict, including a second app.
pub(super) fn inspect(hotkey: &str) -> Result<()> {
    check_bindings(hotkey, &hypr_json("binds")?, true)
}
fn check_bindings(hotkey: &str, binds: &serde_json::Value, inspect: bool) -> Result<()> {
    let candidates = keys(hotkey)?;
    for binding in binds
        .as_array()
        .context("Hyprland did not list its bindings.")?
    {
        if inspect
            && binding["description"]
                .as_str()
                .is_some_and(|d| d.starts_with("Caelum"))
        {
            continue;
        }
        if let Some(key) = binding["key"].as_str()
            && candidates
                .iter()
                .any(|k| key.eq_ignore_ascii_case(&k.key) && binding["modmask"] == k.mask)
        {
            bail!("This shortcut is already in use. Choose another.")
        }
    }
    Ok(())
}
fn shell_path(path: &Path) -> Result<String> {
    let name = path
        .to_str()
        .context("The installed executable path is not UTF-8.")?;
    ensure!(
        !name.chars().any(char::is_control),
        "Invalid executable path."
    );
    Ok(format!("'{}'", name.replace('\'', "'\\''")))
}

fn install_code(cfg: &App, prefix: &str, exe: &Path) -> Result<String> {
    let base = serde_json::to_string(&format!("{} control", shell_path(exe)?))?;
    let mut lua = format!(
        r#"
        if _caelum_native then for _,b in ipairs(_caelum_native.binds) do b:remove() end end
        local c={{binds={{}},held=false,token=0,prefix="{prefix}"}}
        _caelum_native=c
        local function send(action,extra)
            hl.dispatch(hl.dsp.exec_cmd({base}.." "..action.." "..c.prefix..c.token..(extra or "")))
        end
        c.escape=hl.bind("Escape",function() c.held=false; send("cancel") end,
            {{description="Caelum cancel",ignore_mods=true}})
        c.escape:set_enabled(false)
        table.insert(c.binds,c.escape)
        local function start(alternate)
            if c.held then return end
            c.held=true
            c.token=c.token+2-(c.token%2)+alternate
            local w=hl.get_active_window()
            local addr=w and tostring(w.address) or "none"
            if not addr:match("^0x%x+$") then addr="none" end
            send("press"," "..addr)
        end
        local function stop()
            if c.held then c.held=false; send("release") end
        end
    "#
    );
    for (alternate, hotkey) in [&cfg.hotkey, &cfg.alternate_hotkey].into_iter().enumerate() {
        if hotkey.is_empty() {
            continue;
        }
        let label = if (cfg.recording_mode == "hold") == (alternate == 0) {
            "hold to dictate"
        } else {
            "toggle dictation"
        };
        for binding in keys(hotkey)? {
            let chord = serde_json::to_string(&binding.chord)?;
            let key = serde_json::to_string(&binding.key)?;
            let pass = binding.modifier_only;
            writeln!(
                lua,
                r#"
            table.insert(c.binds,hl.bind({chord},function() start({alternate}) end,{{description="Caelum {label}",non_consuming={pass}}}))
            table.insert(c.binds,hl.bind({key},stop,{{release=true,ignore_mods=true,non_consuming=true,
                transparent=true,description="Caelum release"}}))
        "#
            )?;
        }
    }
    Ok(lua)
}

pub(super) struct Hypr {
    prefix: String,
    sequence: u64,
    held: bool,
}
impl Hypr {
    fn install(cfg: &App) -> Result<Self> {
        ensure!(
            hypr_json("status")?["configProvider"] == "lua",
            "Caelum requires Hyprland’s Lua configuration API."
        );
        check_bindings(&cfg.hotkey, &hypr_json("binds")?, false)?;
        if !cfg.alternate_hotkey.is_empty() {
            check_bindings(&cfg.alternate_hotkey, &hypr_json("binds")?, false)?;
        }
        let binding = Self {
            prefix: uuid::Uuid::new_v4().simple().to_string(),
            sequence: 0,
            held: false,
        };
        let code = install_code(cfg, &binding.prefix, &std::env::current_exe()?)?;
        ensure!(
            command("hyprctl", &["eval", &code], None)? == "ok",
            "Hyprland rejected the shortcut."
        );
        Ok(binding)
    }
    fn eval(&self, code: &str) {
        let guarded = format!(
            r#"if _caelum_native and _caelum_native.prefix=="{}" then {code} end"#,
            self.prefix
        );
        let _ = command("hyprctl", &["eval", &guarded], None);
    }
    fn action(&mut self, verb: &str, token: &str, addr: Option<&str>) -> Option<Action> {
        let sequence = token.strip_prefix(&self.prefix)?.parse::<u64>().ok()?;
        match verb {
            "press" if sequence > self.sequence => {
                let addr = addr?;
                if !input::valid_address(addr) && addr != "none" {
                    return None;
                }
                self.sequence = sequence;
                self.held = true;
                Some(if sequence % 2 == 1 {
                    Action::AlternatePress(Some(addr.into()))
                } else {
                    Action::PressAt(addr.into())
                })
            }
            "release" if sequence == self.sequence && self.held && addr.is_none() => {
                self.held = false;
                Some(Action::Release)
            }
            // A short gesture can release before the press process runs.
            // Mark that generation consumed rather than starting a stuck hold.
            "release" if sequence > self.sequence && addr.is_none() => {
                self.sequence = sequence;
                self.held = false;
                Some(Action::Release)
            }
            "cancel" if sequence >= self.sequence && addr.is_none() => {
                self.sequence = sequence;
                self.held = false;
                Some(Action::Cancel)
            }
            _ => None,
        }
    }
}
impl Drop for Hypr {
    fn drop(&mut self) {
        self.eval("for _,b in ipairs(_caelum_native.binds) do b:remove() end; _caelum_native=nil");
    }
}

fn bound_label(shortcuts: &[Shortcut], ui: &Inbox) -> Result<()> {
    let bound = shortcuts
        .iter()
        .find(|s| s.id() == "dictate")
        .context("Desktop did not assign the shortcut.")?;
    let text = bound.trigger_description().trim();
    let _ = ui.try_send(Event::ShortcutStatus(Ok(())));
    let _ = ui.try_send(Event::ShortcutLabel(if text.is_empty() {
        "Assigned by desktop (keys not reported)".into()
    } else {
        text.to_owned()
    }));
    Ok(())
}
async fn portal(
    cfg: &App,
    control: &Control,
    ui: &Inbox,
    stop: async_channel::Receiver<()>,
) -> Result<()> {
    let preferred = trigger(&cfg.hotkey)
        .context("Choose a non-modifier key or use Record / Finish recording.")?;
    let proxy = timeout(5000, async { Ok(GlobalShortcuts::new().await?) }).await?;
    let session = timeout(5000, async {
        Ok(proxy.create_session(Default::default()).await?)
    })
    .await?;
    // ashpd serializes Session as its object path. Ignore unrelated sessions,
    // including simultaneous shortcut grants to other apps.
    let key = serde_json::to_value(&session)?;
    let path = key.as_str().context("Invalid desktop shortcut session.")?;
    let watch = async {
        let activated = proxy.receive_activated().await?;
        let deactivated = proxy.receive_deactivated().await?;
        let changed = proxy.receive_shortcuts_changed().await?;
        let closed = session.receive_closed().await?;
        let mut activated = pin!(activated);
        let mut deactivated = pin!(deactivated);
        let mut changed = pin!(changed);
        let mut closed = pin!(closed);
        let label = if cfg.recording_mode == "hold" {
            "Hold to dictate in Caelum"
        } else {
            "Toggle dictation in Caelum"
        };
        let mut shortcuts =
            vec![NewShortcut::new("dictate", label).preferred_trigger(preferred.as_str())];
        if !cfg.alternate_hotkey.is_empty() {
            let other = trigger(&cfg.alternate_hotkey)
                .context("Choose a non-modifier key for the second shortcut.")?;
            let label = if cfg.recording_mode == "hold" {
                "Toggle dictation in Caelum"
            } else {
                "Hold to dictate in Caelum"
            };
            shortcuts.push(NewShortcut::new("alternate", label).preferred_trigger(other.as_str()));
        }
        let response = proxy
            .bind_shortcuts(&session, &shortcuts, None, Default::default())
            .await?
            .response()?;
        ensure!(
            shortcuts.len() == 1 || response.shortcuts().iter().any(|s| s.id() == "alternate"),
            "Desktop did not assign both shortcuts."
        );
        bound_label(response.shortcuts(), ui)?;
        let mut held = None;
        enum Change {
            Press(bool),
            Release(bool),
            Binding(Vec<Shortcut>),
            Ignore,
            End,
        }
        loop {
            let edge = race(
                async {
                    match activated.next().await {
                        Some(e)
                            if e.session_handle().as_str() == path
                                && matches!(e.shortcut_id(), "dictate" | "alternate") =>
                        {
                            Change::Press(e.shortcut_id() == "alternate")
                        }
                        None => Change::End,
                        _ => Change::Ignore,
                    }
                },
                async {
                    match deactivated.next().await {
                        Some(e)
                            if e.session_handle().as_str() == path
                                && matches!(e.shortcut_id(), "dictate" | "alternate") =>
                        {
                            Change::Release(e.shortcut_id() == "alternate")
                        }
                        None => Change::End,
                        _ => Change::Ignore,
                    }
                },
            );
            let update = race(
                async {
                    match changed.next().await {
                        Some(e) if e.session_handle().as_str() == path => {
                            Change::Binding(e.shortcuts().to_vec())
                        }
                        None => Change::End,
                        _ => Change::Ignore,
                    }
                },
                async {
                    let _ = closed.next().await;
                    Change::End
                },
            );
            match race(edge, update).await {
                Change::Press(other) if held.is_none() => {
                    held = Some(other);
                    control.send(if other {
                        Action::AlternatePress(None)
                    } else {
                        Action::Press
                    });
                }
                Change::Release(other) if held == Some(other) => {
                    held = None;
                    control.send(Action::Release);
                }
                Change::Binding(choices) => bound_label(&choices, ui)?,
                Change::End => {
                    if held.is_some() {
                        control.send(Action::Cancel);
                    }
                    bail!("Desktop shortcut session closed.");
                }
                _ => {}
            }
        }
    };
    let result = race(watch, async {
        let _ = stop.recv().await;
        Ok(())
    })
    .await;
    let _ = timeout(500, async { Ok(session.close().await?) }).await;
    result
}

pub(super) enum Bindings {
    None,
    Hypr(Hypr),
    Portal(async_channel::Sender<()>, thread::JoinHandle<()>),
}
impl Bindings {
    pub(super) fn install(p: &Profile, cfg: &App, control: &Control, ui: &Inbox) -> Self {
        if p.isolated {
            let _ = ui.try_send(Event::ShortcutStatus(Ok(())));
            return Self::None;
        }
        if hyprland(&cfg.backend) {
            let result = Hypr::install(cfg);
            let _ = ui.try_send(Event::ShortcutStatus(
                result.as_ref().map(|_| ()).map_err(ToString::to_string),
            ));
            return result.map_or(Self::None, Self::Hypr);
        }
        let (stop, done) = async_channel::bounded(1);
        let (cfg, control, ui) = (cfg.clone(), control.clone(), ui.clone());
        let _ = ui.try_send(Event::ShortcutStatus(Err(
            "Waiting for desktop shortcut approval…".into(),
        )));
        let thread = thread::spawn(move || {
            if smol::block_on(portal(&cfg, &control, &ui, done)).is_err() {
                let _=ui.try_send(Event::ShortcutStatus(Err("Shortcut inactive: the desktop did not register it. Use Record / Finish recording.".into())));
            }
        });
        Self::Portal(stop, thread)
    }
    pub(super) fn dispatch(&mut self, words: &[&str]) -> Option<Action> {
        match (self, words) {
            (_, [action]) => super::action(action),
            (Self::Hypr(binding), [command, token, rest @ ..])
                if token.starts_with(&binding.prefix) && rest.len() <= 1 =>
            {
                binding.action(command, token, rest.first().copied())
            }
            (_, [command, token]) => super::named_action(command, super::token_id(token)?),
            (_, ["start", token, addr]) if input::valid_address(addr) || *addr == "none" => Some(
                Action::StartToken(super::token_id(token)?, Some((*addr).to_owned())),
            ),
            _ => None,
        }
    }
    pub(super) fn active(&self, enabled: bool) {
        if let Self::Hypr(binding) = self {
            binding.eval(&format!("_caelum_native.escape:set_enabled({enabled})"));
        }
    }
    pub(super) fn remove(&mut self) {
        if let Self::Portal(stop, thread) = std::mem::replace(self, Self::None) {
            let _ = stop.try_send(());
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modifier_chords_support_either_order_and_side() {
        let values = keys("CTRL + SUPER").unwrap();
        assert_eq!(values.len(), 4);
        assert!(
            values
                .iter()
                .any(|k| k.chord == "SUPER + Control_R" && k.mask == 64)
        );
        assert!(
            values
                .iter()
                .any(|k| k.chord == "CTRL + Super_L" && k.mask == 4)
        );
        assert_eq!(trigger("CTRL + SUPER"), None);
        assert_eq!(trigger("SUPER + ALT + V").as_deref(), Some("LOGO+ALT+V"));
        assert_eq!(keys("SUPER + ALT + V").unwrap()[0].mask, 72);
    }
    #[test]
    fn diagnostics_distinguish_the_registered_shortcut_from_another_binding() {
        let mut bindings =
            serde_json::json!([{"key":"v","modmask":72,"description":"Caelum hold to dictate"}]);
        let chord = "SUPER + ALT + V";
        assert!(check_bindings(chord, &bindings, true).is_ok());
        assert!(check_bindings(chord, &bindings, false).is_err());
        bindings[0]["description"] = "Other binding".into();
        assert!(check_bindings(chord, &bindings, true).is_err());
        assert!(check_bindings("SUPER + ALT + X", &bindings, true).is_ok());
    }
    #[test]
    fn delayed_events_cannot_control_a_new_gesture() {
        let mut b = std::mem::ManuallyDrop::new(Hypr {
            prefix: "test".into(),
            sequence: 0,
            held: false,
        });
        assert!(b.action("press", "other1", Some("0x1")).is_none());
        assert!(matches!(
            b.action("press", "test1", Some("0x1")),
            Some(Action::AlternatePress(Some(_)))
        ));
        assert!(b.action("press", "test1", Some("0x1")).is_none());
        assert!(b.action("release", "test2", None).is_some());
        assert!(b.action("press", "test2", Some("0x1")).is_none());
        assert!(b.action("cancel", "test1", None).is_none());
        assert!(b.action("press", "test3", Some("0x1;other")).is_none());
        assert!(matches!(
            b.action("press", "test4", Some("0x1")),
            Some(Action::PressAt(_))
        ));
    }
    #[test]
    fn cli_tokens_and_addresses_survive_independent_control_processes() {
        let mut binding = Bindings::None;
        let Some(Action::StartToken(press, Some(address))) =
            binding.dispatch(&["start", "sequence1", "0x234"])
        else {
            panic!("missing token or address")
        };
        assert_eq!(address, "0x234");
        assert!(
            matches!(binding.dispatch(&["stop", "sequence1"]), Some(Action::StopToken(id)) if id == press)
        );
        assert!(
            binding
                .dispatch(&["start", "sequence1", "0x123/other"])
                .is_none()
        );
        assert!(binding.dispatch(&["press", "unrecognized"]).is_none());
    }
    #[test]
    fn installed_path_is_quoted_at_both_boundaries() {
        let code = install_code(
            &App::default(),
            "test",
            Path::new("/opt/my app's path/caelum"),
        )
        .unwrap();
        assert!(code.contains("control"));
        assert!(!code.contains("hl.unbind"));
        assert_eq!(shell_path(Path::new("/a'b")).unwrap(), "'/a'\\''b'");
    }
}
