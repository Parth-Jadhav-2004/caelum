use super::bindings::Bindings;
use super::*;
use crate::session::Event;
use ksni::blocking::TrayMethods;
use smol::{future::race, stream::StreamExt};
use std::time::Instant;

struct Tray {
    ui: Inbox,
    state: TrayState,
    hotkey: String,
    control: Control,
}
impl ksni::Tray for Tray {
    // ksni stays alive across watcher loss, so is_closed() alone misses it.
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        let _ = self.ui.try_send(Event::Tray(false));
        true
    }
    fn watcher_online(&self) {
        let _ = self.ui.try_send(Event::Tray(true));
    }
    fn id(&self) -> String {
        "io.caelum.Dictation".into()
    }
    fn title(&self) -> String {
        self.state.tooltip()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        // StatusNotifierItem transports ARGB channels in network order.
        // An icon name would take precedence over this live artwork.
        let mut data = self.state.mark.rgba().to_vec();
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data,
        }]
    }
    fn activate(&mut self, _: i32, _: i32) {
        self.control.send(Action::Open);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        self.state
            .items(&self.hotkey)
            .into_iter()
            .map(|(label, action)| {
                ksni::menu::StandardItem {
                    label,
                    enabled: action.is_some(),
                    activate: Box::new(move |tray: &mut Self| {
                        if let Some(action) = &action {
                            tray.control.send(action.clone());
                        }
                    }),
                    ..Default::default()
                }
                .into()
            })
            .collect()
    }
}

// Never put a provider response or transcript in a system notification.
fn notifications() -> async_channel::Sender<(&'static str, bool)> {
    let (tx, rx) = async_channel::unbounded::<(&'static str, bool)>();
    thread::spawn(move || {
        let mut id = 0;
        while let Ok((text, recording)) = rx.recv_blocking() {
            let expire = if recording {
                "--expire-time=0"
            } else {
                "--expire-time=5000"
            };
            if let Ok(value) = command(
                "notify-send",
                &[
                    "--app-name=Caelum",
                    "--print-id",
                    &format!("--replace-id={id}"),
                    expire,
                    "Caelum",
                    text,
                ],
                None,
            ) && let Ok(number) = value.parse::<u32>()
            {
                id = number;
            }
        }
    });
    tx
}
fn report(next: Phase, kind: Kind) -> Option<(&'static str, bool)> {
    if kind != Kind::Dictation {
        return None;
    }
    let text = match next {
        Phase::Starting => "Recording. Release your shortcut or choose Finish recording in Caelum.",
        Phase::Processing => "Processing dictation…",
        Phase::Refining => "Cleaning up your words…",
        Phase::WaitingForFocus => {
            "Return to the original field within 60 seconds to insert your text."
        }
        Phase::Retry => "Dictation failed. Retry or cancel in Caelum.",
        _ => return None,
    };
    Some((text, next == Phase::Starting))
}

async fn watch_session(control: Control) -> Result<()> {
    let conn = zbus::Connection::system().await?;
    let manager = zbus::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?;
    let mut suspend = manager.receive_signal("PrepareForSleep").await?;
    let path: zbus::zvariant::OwnedObjectPath = manager
        .call("GetSessionByPID", &(std::process::id(),))
        .await?;
    let session = zbus::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        path,
        "org.freedesktop.login1.Session",
    )
    .await?;
    let mut lock = session.receive_signal("Lock").await?;
    loop {
        let cancel = race(async { lock.next().await.map(|_| true) }, async {
            suspend
                .next()
                .await
                .map(|m| m.body().deserialize::<bool>().unwrap_or(true))
        })
        .await;
        match cancel {
            Some(true) => control.send(Action::Lock),
            Some(false) => {}
            None => return Ok(()),
        }
    }
}

enum Wake {
    Message(System),
    Socket,
    Check,
}
fn pump(
    p: Profile,
    control: Control,
    ui: &Inbox,
    mut cfg: App,
    rx: async_channel::Receiver<System>,
    report_state: Report,
) -> Result<()> {
    let endpoint = Endpoint::new(&p)?;
    let listener = smol::Async::new(endpoint.listener.try_clone()?)?;
    let _monitor = smol::spawn(watch_session(control.clone()));
    let mut phase = Phase::Idle;
    let mut tray = if p.isolated {
        None
    } else {
        Tray {
            ui: ui.clone(),
            control: control.clone(),
            state: TrayState::default(),
            hotkey: cfg.hotkey.clone(),
        }
        .spawn()
        .ok()
    };
    let _ = ui.try_send(Event::Tray(tray.is_some()));
    let messages = notifications();
    let mut announced = false;
    let mut binding = Bindings::install(&p, &cfg, &control, ui);
    let mut checked = Instant::now();
    loop {
        // No idle polling. Socket, app and compositor events wake the host.
        let active = phase.busy() || phase == Phase::Retry;
        let check = async {
            if active {
                smol::Timer::at(checked + Duration::from_millis(750)).await;
            } else if tray.is_some() {
                smol::Timer::after(Duration::from_secs(10)).await;
            } else {
                smol::future::pending::<()>().await;
            }
            Ok(Wake::Check)
        };
        let next: Result<Wake> = smol::block_on(race(
            check,
            race(
                async {
                    listener.readable().await?;
                    Ok(Wake::Socket)
                },
                async { Ok(Wake::Message(rx.recv().await.unwrap_or(System::Shutdown))) },
            ),
        ));
        match next? {
            Wake::Socket => endpoint.accept(|line| {
                if line == "status" {
                    return report_state.json(&p, &cfg);
                }
                let words = line.split_ascii_whitespace().collect::<Vec<_>>();
                if let Some(action) = binding.dispatch(&words) {
                    control.send(action);
                    "ok".into()
                } else {
                    "invalid".into()
                }
            }),
            Wake::Check => {
                if tray.as_ref().is_some_and(|t| t.is_closed()) {
                    tray = None;
                    let _ = ui.try_send(Event::Tray(false));
                }
                if active && (checked.elapsed() > Duration::from_secs(3) || locked()) {
                    control.send(Action::Lock);
                }
                checked = Instant::now();
            }
            Wake::Message(System::Configure(next)) => {
                if phase != Phase::Stopped
                    && (cfg.hotkey != next.hotkey
                        || cfg.alternate_hotkey != next.alternate_hotkey
                        || cfg.backend != next.backend
                        || cfg.recording_mode != next.recording_mode)
                {
                    binding.remove();
                    binding = Bindings::install(&p, &next, &control, ui);
                    if active {
                        binding.active(true);
                    }
                }
                if cfg.hotkey != next.hotkey
                    && let Some(tray) = &tray
                {
                    tray.update(|tray| tray.hotkey = next.hotkey.clone());
                }
                cfg = next;
            }
            Wake::Message(System::Status(next, kind)) => {
                if phase == next {
                    continue;
                }
                if next == Phase::Stopped {
                    binding.remove();
                } else if phase == Phase::Stopped && next == Phase::Idle {
                    binding = Bindings::install(&p, &cfg, &control, ui);
                }
                let now = next.busy() || next == Phase::Retry;
                if active != now {
                    binding.active(now);
                    checked = Instant::now();
                }
                if !p.isolated
                    && !hyprland(&cfg.backend)
                    && let Some(info) = report(next, kind)
                {
                    announced = true;
                    let _ = messages.try_send(info);
                }
                phase = next;
            }
            Wake::Message(System::Tray(state)) => {
                if let Some(tray) = &tray {
                    tray.update(|t| t.state = state);
                }
            }
            Wake::Message(System::Outcome(text)) => {
                // Idle precedes both delivery and cancellation. Wait for the
                // actual result before replacing the recording notification.
                if !p.isolated && (announced || text.starts_with("Text wasn’t inserted")) {
                    let _ = messages.try_send((text, false));
                }
                announced = false;
            }
            Wake::Message(System::Shutdown) => break,
        }
    }
    binding.remove();
    if let Some(tray) = tray {
        tray.shutdown().wait();
    }
    Ok(())
}

pub fn start(p: Profile, control: Control, ui: Inbox, cfg: App) -> Host {
    let (tx, rx) = async_channel::unbounded();
    let report = Report::default();
    let for_host = report.clone();
    let thread = thread::Builder::new()
        .name("caelum-desktop".into())
        .spawn(move || {
            if let Err(e) = pump(p, control, &ui, cfg, rx, for_host) {
                let _ = ui.try_send(Event::Tray(false));
                let _ = ui.try_send(Event::ShortcutStatus(Err(e.to_string())));
            }
        })
        .expect("Could not start desktop listener");
    Host {
        report,
        tx,
        thread: Some(thread),
    }
}
pub fn validate_hotkey(current: &App, next: &App) -> Result<()> {
    crate::config::validate_shortcut(&next.hotkey)?;
    if !next.alternate_hotkey.is_empty()
        && hyprland(&next.backend)
        && (current.alternate_hotkey != next.alternate_hotkey || !hyprland(&current.backend))
    {
        bindings::inspect(&next.alternate_hotkey)?;
    }
    if hyprland(&next.backend) && (!hyprland(&current.backend) || current.hotkey != next.hotkey) {
        bindings::inspect(&next.hotkey)?;
    }
    Ok(())
}
pub fn decorate(_: &gpui::Window, _: bool) {}
// GPUI maps X11 windows during creation, even for a background launch.
// Hiding a tray window needs UnmapWindow. Minimizing leaves a taskbar item.
fn map_x11(id: u32, show: bool) -> Result<()> {
    use x11rb::protocol::xproto::ConnectionExt;
    let (connection, _) = x11rb::connect(None)?;
    if show {
        connection.map_window(id)?.check()?;
    } else {
        connection.unmap_window(id)?.check()?;
    }
    Ok(())
}
fn x11_window(window: &gpui::Window) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window)
        .ok()
        .map(|h| h.as_raw())
    {
        Some(RawWindowHandle::Xcb(h)) => Some(h.window.get()),
        Some(RawWindowHandle::Xlib(h)) => u32::try_from(h.window).ok(),
        _ => None,
    }
}

pub fn visibility(window: &gpui::Window, show: bool) -> bool {
    let mapped = x11_window(window).is_some_and(|id| map_x11(id, show).is_ok());
    if show {
        window.activate_window();
    } else if !mapped {
        window.minimize_window();
    }
    true
}
pub fn x11_display() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some()
}

pub fn indicator_options(mut options: gpui::WindowOptions) -> gpui::WindowOptions {
    use gpui::layer_shell::*;
    if !x11_display() && hyprland("auto") {
        // Layer surfaces cannot request an interactive window move. Anchor a
        // transparent surface to the work area and move its input region instead.
        options.window_bounds = Some(gpui::WindowBounds::Windowed(Default::default()));
        options.kind = gpui::WindowKind::LayerShell(LayerShellOptions {
            namespace: "caelum-indicator".into(),
            anchor: Anchor::all(),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        });
        options.window_background = gpui::WindowBackgroundAppearance::Transparent;
    }
    options
}

pub struct X11Pill {
    connection: x11rb::rust_connection::RustConnection,
    id: u32,
    root: u32,
    min: [i32; 2],
    max: [i32; 2],
}

impl X11Pill {
    pub fn move_to_pointer(&self, offset: gpui::Point<gpui::Pixels>, scale: f32) -> Result<()> {
        use x11rb::{
            connection::Connection,
            protocol::xproto::{ConfigureWindowAux, ConnectionExt},
        };
        // Motion events queued before a move have stale window-relative coordinates.
        let pointer = self.connection.query_pointer(self.root)?.reply()?;
        let coord = |axis: usize, root: i16, delta: gpui::Pixels| {
            (i32::from(root) - (f32::from(delta) * scale).round() as i32)
                .clamp(self.min[axis], self.max[axis])
        };
        let position = ConfigureWindowAux::new()
            .x(coord(0, pointer.root_x, offset.x))
            .y(coord(1, pointer.root_y, offset.y));
        self.connection.configure_window(self.id, &position)?;
        self.connection.flush()?;
        Ok(())
    }
}

pub fn pill_visibility(window: &gpui::Window, show: bool) {
    if let Some(id) = x11_window(window) {
        let _ = map_x11(id, show);
    }
}

pub fn pill(window: &mut gpui::Window, width: f32) -> Option<X11Pill> {
    if let Some(id) = x11_window(window) {
        window.resize(gpui::size(gpui::px(width), gpui::px(36.)));
        match x11_pill(id, width, window.scale_factor()) {
            Ok(pill) => return Some(pill),
            Err(_) => {
                let _ = map_x11(id, false);
            }
        }
    }
    window.set_input_region(Some(&[]));
    None
}

fn x11_property(
    connection: &x11rb::rust_connection::RustConnection,
    id: u32,
    name: &[u8],
) -> Result<Vec<u32>> {
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    let atom = connection.intern_atom(true, name)?.reply()?.atom;
    if atom == 0 {
        return Ok(vec![]);
    }
    let data = connection
        .get_property(false, id, atom, AtomEnum::CARDINAL, 0, 4096)?
        .reply()?;
    Ok(data.value32().into_iter().flatten().collect())
}

fn x11_work_area(
    connection: &x11rb::rust_connection::RustConnection,
    root: &x11rb::protocol::xproto::Screen,
) -> Result<[u32; 4]> {
    let desktop = x11_property(connection, root.root, b"_NET_CURRENT_DESKTOP")?
        .first()
        .copied()
        .unwrap_or(0) as usize;
    let work = x11_property(connection, root.root, b"_NET_WORKAREA")?;
    Ok(work
        .as_chunks::<4>()
        .0
        .get(desktop)
        .copied()
        .filter(|area| (area[2] as i32) > 0 && (area[3] as i32) > 0)
        .unwrap_or([
            0,
            0,
            root.width_in_pixels.into(),
            root.height_in_pixels.into(),
        ]))
}

pub fn center_desktop(window: &gpui::Window) -> bool {
    x11_window(window).is_some_and(|id| center_x11(id, window.scale_factor()).is_ok())
}

fn center_x11(id: u32, scale: f32) -> Result<()> {
    use x11rb::{
        connection::Connection,
        protocol::{
            randr::ConnectionExt as _,
            xproto::{ConfigureWindowAux, ConnectionExt as _},
        },
    };
    let (connection, _) = x11rb::connect(None)?;
    let geometry = connection.get_geometry(id)?.reply()?;
    let root = connection
        .setup()
        .roots
        .iter()
        .find(|screen| screen.root == geometry.root)
        .context("Missing X11 screen")?;
    let origin = connection
        .translate_coordinates(id, root.root, 0, 0)?
        .reply()?;
    let setup = [
        origin.dst_x.into(),
        origin.dst_y.into(),
        geometry.width.into(),
        geometry.height.into(),
    ];
    // GPUI's X11 display and _NET_WORKAREA can both span multiple monitors.
    let monitors = connection
        .randr_get_monitors(root.root, true)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .into_iter()
        .flat_map(|reply| reply.monitors)
        .filter(|m| m.width > 0 && m.height > 0)
        .map(|m| [m.x.into(), m.y.into(), m.width.into(), m.height.into()]);
    let frame = x11_property(&connection, id, b"_NET_FRAME_EXTENTS")?
        .try_into()
        .unwrap_or_default();
    let work = x11_work_area(&connection, root)?.map(|n| n as i32);
    let [x, y, width, height] =
        crate::platform::x11_geometry::desktop_bounds(setup, monitors, work, frame, scale);
    let bounds = ConfigureWindowAux::new()
        .x(x)
        .y(y)
        .width(width as u32)
        .height(height as u32);
    connection.configure_window(id, &bounds)?.check()?;
    Ok(())
}

// GPUI PopUp windows use override-redirect, so a press never asks the
// window manager to activate the pill. The bounding mask also clips input.
fn x11_pill(id: u32, width: f32, scale: f32) -> Result<X11Pill> {
    use x11rb::{
        connection::Connection,
        protocol::{
            shape::{ConnectionExt as _, SK, SO},
            xproto::{ClipOrdering, ConfigureWindowAux, ConnectionExt as _, Rectangle, StackMode},
        },
    };
    let (connection, screen) = x11rb::connect(None)?;
    let root = &connection.setup().roots[screen];
    let root_id = root.root;
    let [left, top, available, height] = x11_work_area(&connection, root)?;
    let scaled = |n: f32| (n * scale).round().max(1.) as u16;
    let w = scaled(width);
    let h = scaled(36.);
    let x = (left as i32).saturating_add((available as i32).saturating_sub(i32::from(w)) / 2);
    let y = (top as i32)
        .saturating_add(height as i32)
        .saturating_sub(i32::from(h) + i32::from(scaled(24.)));
    let position = ConfigureWindowAux::new()
        .x(x)
        .y(y)
        .width(u32::from(w))
        .height(u32::from(h))
        .stack_mode(StackMode::ABOVE);
    connection.configure_window(id, &position)?.check()?;
    // Keep a true rounded window even on desktops without a compositor.
    let r = f32::from(h) / 2.;
    let mask = (0..h)
        .map(|y| {
            let dy = f32::from(y) + 0.5 - r;
            let inset = (r - (r * r - dy * dy).sqrt()).round() as u16;
            Rectangle {
                x: inset as i16,
                y: y as i16,
                width: w.saturating_sub(2 * inset),
                height: 1,
            }
        })
        .collect::<Vec<_>>();
    connection
        .shape_rectangles(
            SO::SET,
            SK::BOUNDING,
            ClipOrdering::UNSORTED,
            id,
            0,
            0,
            &mask,
        )?
        .check()?;
    Ok(X11Pill {
        connection,
        id,
        root: root_id,
        min: [left as i32, top as i32],
        max: [
            left as i32 + (available as i32 - i32::from(w)).max(0),
            top as i32 + (height as i32 - i32::from(h)).max(0),
        ],
    })
}

#[test]
fn microphone_and_practice_do_not_send_dictation_notifications() {
    for phase in [
        Phase::Starting,
        Phase::Processing,
        Phase::Refining,
        Phase::Retry,
    ] {
        assert!(report(phase, Kind::Dictation).is_some());
        assert!(report(phase, Kind::Practice).is_none());
        assert!(report(phase, Kind::Microphone).is_none());
    }
    assert!(report(Phase::Idle, Kind::Dictation).is_none());
}
