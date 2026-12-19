use super::*;
use crate::session::Event;
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, RemoteDesktop::*},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};
mod input;
pub use input::{desktop, locked};

static OWNER: AtomicUsize = AtomicUsize::new(0);
static FOCUS: AtomicU64 = AtomicU64::new(0);
// Expose a single duration to 'control status'. Never pass pointers or
// transcript text across a Win32 message boundary.
static LAST_DISPATCH: AtomicU64 = AtomicU64::new(0);
pub fn record_latency(ms: f64) {
    LAST_DISPATCH.store((ms * 1000.).round() as u64 + 1, Ordering::Release);
}
const QUERY: u32 = WM_APP + 43;
const PHASES: [Phase; 9] = [
    Phase::Idle,
    Phase::Starting,
    Phase::Listening,
    Phase::Processing,
    Phase::Refining,
    Phase::Retry,
    Phase::Paused,
    Phase::Stopped,
    Phase::WaitingForFocus,
];
const MENU: u32 = WM_APP + 40;
const TRAY_CLICK: u32 = WM_APP + 44;
const CONTROL: u32 = WM_APP + 41;
const TRANSITION: u32 = WM_APP + 42;
const VERBS: [&str; 14] = [
    "app", "open", "start", "stop", "toggle", "cancel", "pause", "resume", "retry", "quit",
    "press", "release", "reload", "settings",
];
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn window_name(p: &Profile) -> Vec<u16> {
    wide(&format!(
        "Caelum.Native.{}",
        crate::models::sha256_bytes(p.data.to_string_lossy().to_lowercase().as_bytes())
    ))
}
// The tray thread drains its mailbox before blocking. A command sent even
// before the window exists is therefore visible on its first iteration.
pub(super) fn wake() {
    let window = OWNER.load(Ordering::Acquire) as HWND;
    if !window.is_null() {
        unsafe {
            PostMessageW(window, WM_NULL, 0, 0);
        }
    }
}

fn down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}
pub fn request(p: &Profile, verb: &str) -> Result<String> {
    if verb != "status" {
        ensure!(
            signal(p, if verb == "shutdown" { "quit" } else { verb }),
            "Caelum is not running or the command was rejected."
        );
        return Ok("ok".into());
    }
    unsafe {
        let window = FindWindowW(window_name(p).as_ptr(), null());
        ensure!(!window.is_null(), "Caelum is not running.");
        let mut value = 0;
        ensure!(
            SendMessageTimeoutW(window, QUERY, 0, 0, SMTO_ABORTIFHUNG, 1000, &mut value) != 0,
            "Caelum did not respond."
        );
        let state = PHASES
            .get(value.wrapping_sub(1))
            .ok_or_else(|| anyhow::anyhow!("Unknown session state."))?;
        let mut micros = 0;
        let _ = SendMessageTimeoutW(window, QUERY, 1, 0, SMTO_ABORTIFHUNG, 1000, &mut micros);
        let metrics = micros.checked_sub(1).map(|value| {
            serde_json::json!({
                "release_to_dispatch_ms":value as f64 / 1000.,
                "visible_insertion_observed":false,
                "clipboard_fallback":false,
            })
        });
        Ok(serde_json::json!({
            "state":state.label(), "paused":*state == Phase::Paused,
            "pending_audio":matches!(state, Phase::Processing | Phase::Refining | Phase::Retry),
            "metrics":metrics.into_iter().collect::<Vec<_>>(),
        })
        .to_string())
    }
}
pub(super) fn signal(p: &Profile, verb: &str) -> bool {
    let (verb, token) = match verb.split_once(' ') {
        Some((name @ ("start" | "stop" | "cancel"), token)) => {
            let Some(id) = super::token_id(token) else {
                return false;
            };
            (name, id as isize)
        }
        Some(_) => return false,
        None => (verb, 0),
    };
    let Some(id) = VERBS.iter().position(|v| *v == verb) else {
        return false;
    };
    unsafe {
        let window = FindWindowW(window_name(p).as_ptr(), null());
        if window.is_null() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if matches!(verb, "app" | "open" | "settings") {
            AllowSetForegroundWindow(pid);
        }
        PostMessageW(window, CONTROL, id, token) != 0
    }
}

struct Chord {
    groups: Vec<Vec<u16>>,
    modifiers: u32,
    key: Option<u16>,
}
impl Chord {
    fn parse(hotkey: &str) -> Result<Self> {
        crate::config::validate_shortcut(hotkey)?;
        let mut modifiers = 0;
        let mut key = None;
        let mut groups = Vec::new();
        for name in hotkey.split('+').map(str::trim) {
            groups.push(match name {
                "SUPER" => {
                    modifiers |= MOD_WIN;
                    vec![VK_LWIN, VK_RWIN]
                }
                "CTRL" => {
                    modifiers |= MOD_CONTROL;
                    vec![VK_CONTROL]
                }
                "ALT" => {
                    modifiers |= MOD_ALT;
                    vec![VK_MENU]
                }
                "SHIFT" => {
                    modifiers |= MOD_SHIFT;
                    vec![VK_SHIFT]
                }
                _ => {
                    let vk = if name == "SPACE" {
                        VK_SPACE
                    } else if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
                        u16::from(name.as_bytes()[0])
                    } else if let Some(n) = name
                        .strip_prefix('F')
                        .and_then(|s| s.parse::<u16>().ok())
                        .filter(|n| (1..=24).contains(n))
                    {
                        VK_F1 + n - 1
                    } else {
                        bail!("Unsupported Windows shortcut key {name}.")
                    };
                    key = Some(vk);
                    vec![vk]
                }
            });
        }
        Ok(Self {
            groups,
            modifiers,
            key,
        })
    }
    fn pressed(&self) -> bool {
        self.groups
            .iter()
            .all(|group| group.iter().copied().any(down))
    }
    fn register(&self, window: HWND, id: i32) -> Result<()> {
        if let Some(key) = self.key {
            ensure!(
                unsafe {
                    RegisterHotKey(window, id, self.modifiers | MOD_NOREPEAT, u32::from(key))
                } != 0,
                "This Windows shortcut is already in use. Choose another."
            );
        }
        Ok(())
    }
}
pub fn validate_hotkey(current: &App, next: &App) -> Result<()> {
    for (old, new) in [
        (&current.hotkey, &next.hotkey),
        (&current.alternate_hotkey, &next.alternate_hotkey),
    ] {
        if new.is_empty() {
            continue;
        }
        let chord = Chord::parse(new)?;
        if old != new && chord.key.is_some() {
            chord.register(null_mut(), 1)?;
            unsafe {
                UnregisterHotKey(null_mut(), 1);
            }
        }
    }
    Ok(())
}
unsafe extern "system" fn focus_event(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    FOCUS.fetch_add(1, Ordering::AcqRel);
}
unsafe extern "system" fn procedure(window: HWND, code: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match code {
            // Shell callbacks can arrive directly in the window procedure.
            // Return to Explorer before starting the modal popup on the pump.
            MENU => {
                let event = l as u16 as u32;
                if matches!(
                    event,
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_CONTEXTMENU
                ) {
                    PostMessageW(window, TRAY_CLICK, w, event as isize);
                }
                0
            }
            QUERY if w == 1 => LAST_DISPATCH.load(Ordering::Acquire) as isize,
            QUERY => GetWindowLongPtrW(window, GWLP_USERDATA) + 1,
            WM_WTSSESSION_CHANGE
                if matches!(
                    w as u32,
                    WTS_SESSION_LOCK
                        | WTS_SESSION_LOGOFF
                        | WTS_CONSOLE_DISCONNECT
                        | WTS_REMOTE_DISCONNECT
                ) =>
            {
                PostMessageW(window, TRANSITION, 0, 0);
                0
            }
            WM_POWERBROADCAST if w as u32 == PBT_APMSUSPEND => {
                PostMessageW(window, TRANSITION, 0, 0);
                1
            }
            WM_ENDSESSION if w != 0 => {
                PostMessageW(window, CONTROL, 9, 0);
                0
            }
            WM_CLOSE => {
                PostMessageW(window, CONTROL, 9, 0);
                0
            }
            _ => DefWindowProcW(window, code, w, l),
        }
    }
}
#[cfg(feature = "desktop")]
fn icon(size: i32) -> HICON {
    let png = include_bytes!("../../assets/icons/128x128.png");
    unsafe { CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, size, size, 0) }
}
// A 32-bit icon resource is a little-endian DIB followed by its one-bit
// mask. Use DWORD storage as required by CreateIconFromResourceEx.
fn tray_icon(mark: Mark) -> HICON {
    let rgba = mark.rgba();
    let mut dib = [0u32; 10 + 32 * 32 + 32];
    dib[..5].copy_from_slice(&[40, 32, 64, 1 | (32 << 16), 0]);
    for (ix, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
        let [r, g, b, a] = *pixel;
        let row = 31 - ix / 32;
        dib[10 + row * 32 + ix % 32] = u32::from_le_bytes([b, g, r, a]);
        if a == 0 {
            dib[10 + 32 * 32 + row] |= (1u32 << (31 - ix % 32)).to_be();
        }
    }
    unsafe {
        CreateIconFromResourceEx(
            dib.as_ptr().cast(),
            size_of_val(&dib) as u32,
            1,
            0x30000,
            32,
            32,
            0,
        )
    }
}

fn notify(hwnd: HWND, icon: HICON, op: u32, state: TrayState) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
        uCallbackMessage: MENU,
        hIcon: icon,
        ..Default::default()
    };
    for (to, from) in data.szTip.iter_mut().zip(state.tooltip().encode_utf16()) {
        *to = from;
    }
    unsafe { Shell_NotifyIconW(op, &data) != 0 }
}
fn menu(window: HWND, state: TrayState, hotkey: &str, control: &Control) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let rows = state.items(hotkey);
        for (index, (label, action)) in rows.iter().enumerate() {
            let flags = if action.is_some() {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            AppendMenuW(
                menu,
                flags,
                index + 1,
                wide(&label.replace('&', "&&")).as_ptr(),
            );
        }
        let previous = GetForegroundWindow();
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        SetForegroundWindow(window);
        let answer = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            window,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(window, WM_NULL, 0, 0);
        let Some((_, Some(action))) = rows.get((answer as usize).wrapping_sub(1)) else {
            return;
        };
        // TrackPopupMenu temporarily focuses the hidden owner. Restore
        // only the preceding window when it still owns the menu handoff.
        // The recording worker then performs its normal focus validation.
        if matches!(action, Action::Start)
            && GetForegroundWindow() == window
            && !previous.is_null()
            && IsWindow(previous) != 0
        {
            SetForegroundWindow(previous);
        }
        control.send(action.clone());
    }
}
pub fn start(p: Profile, control: Control, ui: Inbox, cfg: App) -> Host {
    let (tx, rx) = async_channel::unbounded();
    let thread = thread::Builder::new()
        .name("caelum-tray".into())
        .spawn(move || {
            if let Err(error) = pump(p, control, &ui, cfg, rx) {
                let _ = ui.try_send(Event::Tray(false));
                let _ = ui.try_send(Event::ShortcutStatus(Err(error.to_string())));
            }
        })
        .expect("Could not start desktop message loop");
    Host {
        tx,
        thread: Some(thread),
    }
}
fn pump(
    p: Profile,
    control: Control,
    ui: &Inbox,
    cfg: App,
    rx: async_channel::Receiver<System>,
) -> Result<()> {
    unsafe {
        let name = window_name(&p);
        let instance = GetModuleHandleW(null());
        let cls = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        ensure!(
            RegisterClassW(&cls) != 0,
            "Could not register the desktop integration."
        );
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            name.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        ensure!(!window.is_null(), "Could not attach to the desktop.");
        OWNER.store(window as usize, Ordering::Release);
        let mut state = TrayState::default();
        let mut icon = tray_icon(state.mark);
        let mut phase = Phase::Idle;
        let tray = notify(window, icon, NIM_ADD, state);
        let _ = ui.try_send(Event::Tray(tray));
        let restart = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
        let hooks = [EVENT_OBJECT_FOCUS, EVENT_SYSTEM_FOREGROUND].map(|event| {
            SetWinEventHook(
                event,
                event,
                null_mut(),
                Some(focus_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        });
        let register = |app: &App| {
            UnregisterHotKey(window, 1);
            UnregisterHotKey(window, 2);
            let chord = (|| -> Result<_> {
                let primary = Chord::parse(&app.hotkey)?;
                let alternate = (!app.alternate_hotkey.is_empty())
                    .then(|| Chord::parse(&app.alternate_hotkey))
                    .transpose()?;
                primary.register(window, 1)?;
                if let Some(other) = &alternate
                    && let Err(e) = other.register(window, 2)
                {
                    UnregisterHotKey(window, 1);
                    return Err(e);
                }
                Ok([Some(primary), alternate])
            })();
            let _ = ui.try_send(Event::ShortcutStatus(
                chord.as_ref().map(|_| ()).map_err(|e| e.to_string()),
            ));
            chord.unwrap_or_default()
        };
        let mut current = cfg;
        let mut chord = register(&current);
        let mut pressed = [false; 2];
        let mut escape = false;
        let mut last = Instant::now();
        let mut msg = MSG::default();
        // Normal shortcuts wake on WM_HOTKEY. Poll only the physical release,
        // Escape and modifier-only chords, which RegisterHotKey cannot express.
        let mut timer = 0;
        'messages: loop {
            while let Ok(command) = rx.try_recv() {
                match command {
                    System::Configure(app) => {
                        if phase != Phase::Stopped
                            && (current.hotkey != app.hotkey
                                || current.alternate_hotkey != app.alternate_hotkey
                                || chord[0].is_none())
                        {
                            chord = register(&app);
                            pressed = [false; 2];
                        }
                        current = app;
                    }
                    System::Status(next, _kind) => {
                        if next == Phase::Stopped {
                            UnregisterHotKey(window, 1);
                            pressed = [false; 2];
                            UnregisterHotKey(window, 2);
                            chord = [None, None];
                        } else if phase == Phase::Stopped && next == Phase::Idle {
                            chord = register(&current);
                        }
                        if !phase.busy() && phase != Phase::Retry {
                            last = Instant::now();
                        }
                        phase = next;
                        SetWindowLongPtrW(
                            window,
                            GWLP_USERDATA,
                            PHASES.iter().position(|s| *s == phase).unwrap_or(0) as isize,
                        );
                    }
                    System::Tray(next) => {
                        if state.mark != next.mark {
                            let replacement = tray_icon(next.mark);
                            if !replacement.is_null() {
                                if !icon.is_null() {
                                    DestroyIcon(icon);
                                }
                                icon = replacement;
                            }
                        }
                        state = next;
                        notify(window, icon, NIM_MODIFY, state);
                    }
                    System::Shutdown => break 'messages,
                }
            }
            let poll = pressed.contains(&true)
                || phase.busy()
                || phase == Phase::Retry
                || chord.iter().flatten().any(|c| c.key.is_none());
            if poll && timer == 0 {
                last = Instant::now();
                timer = SetTimer(window, 1, 20, None);
            } else if !poll && timer != 0 {
                KillTimer(window, 1);
                timer = 0;
            }
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                break;
            }
            match msg.message {
                WM_TIMER | WM_HOTKEY => {
                    let now = Instant::now();
                    let active = chord
                        .each_ref()
                        .map(|c| c.as_ref().is_some_and(Chord::pressed));
                    let cancel = down(VK_ESCAPE);
                    if now.duration_since(last) > Duration::from_secs(2)
                        && (phase.busy() || phase == Phase::Retry)
                    {
                        control.send(Action::Lock);
                    } else if cancel && !escape && (phase.busy() || phase == Phase::Retry) {
                        control.send(Action::Cancel);
                    } else {
                        for (i, binding) in chord.iter().enumerate() {
                            let Some(binding) = binding else { continue };
                            let fired = msg.message == WM_HOTKEY && msg.wParam == i + 1;
                            if fired || (!pressed[i] && active[i] && binding.key.is_none()) {
                                control.send(if i == 0 {
                                    Action::Press
                                } else {
                                    Action::AlternatePress(None)
                                });
                                if !active[i] {
                                    control.send(Action::Release);
                                }
                            } else if !active[i] && pressed[i] {
                                control.send(Action::Release);
                            }
                        }
                    }
                    pressed = active;
                    escape = cancel;
                    last = now;
                }
                TRAY_CLICK => match msg.lParam as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => control.send(Action::Open),
                    WM_RBUTTONUP | WM_CONTEXTMENU => menu(window, state, &current.hotkey, &control),
                    _ => {}
                },
                CONTROL => {
                    if let Some(action) = VERBS.get(msg.wParam).and_then(|v| {
                        if msg.lParam == 0 {
                            super::action(v)
                        } else {
                            super::named_action(v, msg.lParam as u64)
                        }
                    }) {
                        control.send(action);
                    }
                }
                TRANSITION => control.send(Action::Lock),
                n if n == restart && restart != 0 => {
                    let _ = ui.try_send(Event::Tray(notify(window, icon, NIM_ADD, state)));
                }
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        for hook in hooks {
            if !hook.is_null() {
                UnhookWinEvent(hook);
            }
        }
        WTSUnRegisterSessionNotification(window);
        KillTimer(window, 1);
        UnregisterHotKey(window, 1);
        UnregisterHotKey(window, 2);
        notify(window, icon, NIM_DELETE, state);
        if !icon.is_null() {
            DestroyIcon(icon);
        }
        OWNER.store(0, Ordering::Release);
        DestroyWindow(window);
        UnregisterClassW(name.as_ptr(), instance);
    }
    Ok(())
}

fn startup_path() -> Result<PathBuf> {
    use anyhow::Context;
    Ok(
        PathBuf::from(std::env::var_os("APPDATA").context("Windows startup folder unavailable.")?)
            .join(r"Microsoft\Windows\Start Menu\Programs\Startup\Caelum.lnk"),
    )
}
pub fn autostart(profile: &Profile) -> bool {
    !profile.isolated && startup_path().is_ok_and(|path| path.is_file())
}
pub fn set_autostart(profile: &Profile, enable: bool) -> Result<()> {
    shortcut(profile, true, enable)
}
pub fn install_launcher(profile: &Profile) -> Result<()> {
    shortcut(profile, false, true)
}
fn shortcut(profile: &Profile, at_login: bool, enable: bool) -> Result<()> {
    ensure!(
        !profile.isolated,
        "Login startup is unavailable in a test profile."
    );
    let mut path = startup_path()?;
    if !at_login {
        path = path
            .parent()
            .and_then(|p| p.parent())
            .unwrap()
            .join("Caelum.lnk");
    }
    if enable {
        write_shortcut(&path, &std::env::current_exe()?, at_login)?;
    } else if path.try_exists()? {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn write_shortcut(path: &std::path::Path, exe: &std::path::Path, at_login: bool) -> Result<()> {
    use ::windows::{
        Win32::{
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile},
            UI::Shell::{IShellLinkW, ShellLink},
        },
        core::{HSTRING, Interface},
    };
    let _com = input::Apartment::init()?;
    ensure!(!path.is_symlink(), "Choose a regular shortcut file.");
    std::fs::create_dir_all(path.parent().unwrap())?;
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe.as_os_str()))?;
        link.SetArguments(&HSTRING::from(if at_login { "--background" } else { "" }))?;
        link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap().as_os_str()))?;
        link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(path.as_os_str()), true)?;
    }
    Ok(())
}

fn owned_shortcut(path: &std::path::Path, exe: &std::path::Path) -> Result<bool> {
    use ::windows::{
        Win32::{
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
            UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink},
        },
        core::{HSTRING, Interface},
    };
    use std::os::windows::ffi::OsStringExt;
    if path.is_symlink() || !path.is_file() {
        return Ok(false);
    }
    let _com = input::Apartment::init()?;
    let mut raw = vec![0u16; 32768];
    // Read the stored target only. Resolving a shortcut can access the network
    // or prompt the user, and is unnecessary for an exact local path check.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        link.GetPath(&mut raw, null_mut(), SLGP_RAWPATH.0 as u32)?;
    }
    let len = raw.iter().position(|&x| x == 0).unwrap_or(raw.len());
    Ok(std::ffi::OsString::from_wide(&raw[..len]).eq_ignore_ascii_case(exe.as_os_str()))
}

// Update shortcuts belonging to this installation, including its Tauri launcher.
pub fn installer_shortcuts(remove: bool, preview: Option<&std::path::Path>) -> Result<()> {
    let exe = std::env::current_exe()?;
    let legacy = exe.with_file_name("caelum-desktop.exe");
    let startup = startup_path()?;
    let menu = startup.parent().and_then(|p| p.parent()).unwrap();
    for file in [
        &startup,
        &menu.join("Caelum.lnk"),
        &menu.join("Caelum Native.lnk"),
    ] {
        let current = owned_shortcut(file, &exe).unwrap_or(false);
        let old_startup = !remove
            && file == &startup
            && (owned_shortcut(file, &legacy)?
                || match preview {
                    Some(target) => owned_shortcut(file, target)?,
                    None => false,
                });
        if !current && !old_startup {
            continue;
        }
        if remove {
            std::fs::remove_file(file)?;
        } else if file == &startup {
            write_shortcut(file, &exe, true)?;
        } else if file
            .file_name()
            .is_some_and(|name| name == "Caelum Native.lnk")
        {
            std::fs::remove_file(file)?;
        }
    }
    Ok(())
}

#[test]
fn installer_identifies_only_its_own_links() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("Caelum.lnk");
    let exe = std::env::current_exe()?;
    assert!(!owned_shortcut(&file, &exe)?);
    write_shortcut(&file, &exe, true)?;
    assert!(owned_shortcut(&file, &exe)?);
    assert!(!owned_shortcut(&file, &temp.path().join("caelum.exe"))?);
    Ok(())
}

#[cfg(feature = "desktop")]
fn hwnd(window: &gpui::Window) -> Option<HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let RawWindowHandle::Win32(w) = HasWindowHandle::window_handle(window).ok()?.as_raw() {
        Some(w.hwnd.get() as HWND)
    } else {
        None
    }
}
#[cfg(any(feature = "desktop", test))]
fn desktop_bounds(area: RECT, dpi: i32, frame: (i32, i32)) -> (i32, i32, i32, i32) {
    let width = area.right - area.left;
    let height = area.bottom - area.top;
    let w = (960 * dpi / 96 + frame.0).min(width);
    let h = (720 * dpi / 96 + frame.1).min(height);
    (
        area.left + (width - w) / 2,
        area.top + (height - h) / 2,
        w,
        h,
    )
}

// GPUI's resize preserves the setup origin and takes a client size. Position the
// entire decorated window in one operation, in the monitor's device pixels.
#[cfg(feature = "desktop")]
pub fn center_desktop(window: &gpui::Window) -> bool {
    use windows_sys::Win32::{Graphics::Gdi::*, UI::HiDpi::GetDpiForWindow};
    let Some(h) = hwnd(window) else { return false };
    unsafe {
        if IsZoomed(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut outer = RECT::default();
        let mut client = RECT::default();
        let dpi = GetDpiForWindow(h);
        if dpi == 0
            || GetMonitorInfoW(monitor, &mut info) == 0
            || GetWindowRect(h, &mut outer) == 0
            || GetClientRect(h, &mut client) == 0
        {
            return false;
        }
        let frame = (
            outer.right - outer.left - client.right,
            outer.bottom - outer.top - client.bottom,
        );
        let (x, y, width, height) = desktop_bounds(info.rcWork, dpi as i32, frame);
        SetWindowPos(
            h,
            std::ptr::null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) != 0
    }
}

#[cfg(feature = "desktop")]
pub fn decorate(window: &gpui::Window, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    if let Some(h) = hwnd(window) {
        unsafe {
            let flag = i32::from(dark);
            DwmSetWindowAttribute(
                h,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&flag as *const i32).cast(),
                4,
            );
            if SendMessageW(h, WM_GETICON, ICON_SMALL as usize, 0) == 0 {
                SendMessageW(h, WM_SETICON, ICON_SMALL as usize, icon(16) as isize);
                SendMessageW(h, WM_SETICON, ICON_BIG as usize, icon(48) as isize);
            }
        }
    }
}
#[cfg(feature = "desktop")]
pub fn visibility(window: &gpui::Window, show: bool) -> bool {
    if let Some(h) = hwnd(window) {
        unsafe {
            if show {
                ShowWindow(
                    h,
                    if IsIconic(h) != 0 {
                        SW_RESTORE
                    } else {
                        SW_SHOW
                    },
                );
                SetForegroundWindow(h);
            } else {
                ShowWindow(h, SW_HIDE);
            }
        }
        true
    } else {
        false
    }
}
// GPUI normally activates a window on mouse down. Handle the drag here so
// the editor keeps keyboard focus and remains the dictation target.
#[cfg(feature = "desktop")]
unsafe extern "system" fn pill_input(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    offset: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_NCHITTEST => return HTCLIENT as LRESULT,
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
            WM_LBUTTONDOWN => {
                // Store the grab point in client pixels on this window.
                SetWindowSubclass(h, Some(pill_input), id, lp as usize);
                SetCapture(h);
                return 0;
            }
            WM_MOUSEMOVE if GetCapture() == h => {
                let mut rect = RECT::default();
                if GetWindowRect(h, &mut rect) != 0 {
                    let dx = lp as i16 as i32 - offset as i16 as i32;
                    let dy = (lp >> 16) as i16 as i32 - (offset >> 16) as i16 as i32;
                    use windows_sys::Win32::Graphics::Gdi::*;
                    let pointer = POINT {
                        x: rect.left + lp as i16 as i32,
                        y: rect.top + (lp >> 16) as i16 as i32,
                    };
                    let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut info) == 0 {
                        return 0;
                    }
                    let area = info.rcWork;
                    let right = area.right - (rect.right - rect.left);
                    let bottom = area.bottom - (rect.bottom - rect.top);
                    SetWindowPos(
                        h,
                        null_mut(),
                        (rect.left + dx).clamp(area.left, right.max(area.left)),
                        (rect.top + dy).clamp(area.top, bottom.max(area.top)),
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return 0;
            }
            WM_LBUTTONUP | WM_CANCELMODE if GetCapture() == h => {
                ReleaseCapture();
                return 0;
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(h, Some(pill_input), id);
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}

#[cfg(feature = "desktop")]
pub fn pill_visibility(window: &gpui::Window, show: bool) {
    if let Some(h) = hwnd(window) {
        unsafe {
            if !show && GetCapture() == h {
                ReleaseCapture();
            }
            ShowWindow(h, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

#[cfg(feature = "desktop")]
pub fn pill(window: &mut gpui::Window, width: f32) {
    use windows_sys::Win32::{Graphics::Gdi::*, UI::HiDpi::GetDpiForWindow};
    let Some(h) = hwnd(window) else { return };
    unsafe {
        let flags = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        SetWindowSubclass(h, Some(pill_input), 1, 0);
        if flags & style != style || flags & WS_EX_TRANSPARENT != 0 {
            SetWindowLongW(
                h,
                GWL_EXSTYLE,
                ((flags | style) & !(WS_EX_APPWINDOW | WS_EX_TRANSPARENT)) as i32,
            );
            SetWindowLongW(h, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as i32);
            SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA);
        }
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        // A new popup can start on a different display. Moving a per-monitor
        // aware window updates its DPI synchronously, so use the new scale
        // for the final position and clip if it changed.
        let place = |scale| {
            let (x, y, w, height) = pill_bounds(info.rcWork, width as i32, scale);
            SetWindowPos(
                h,
                HWND_TOPMOST,
                x,
                y,
                w,
                height,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            (w, height)
        };
        let initial = GetDpiForWindow(h).max(96) as i32;
        let mut dimensions = place(initial);
        let current = GetDpiForWindow(h).max(96) as i32;
        if current != initial {
            dimensions = place(current);
        }
        let (w, height) = dimensions;
        let clip = CreateRoundRectRgn(0, 0, w + 1, height + 1, height, height);
        if !clip.is_null() && SetWindowRgn(h, clip, 1) == 0 {
            DeleteObject(clip);
        }
    }
}

#[cfg(any(feature = "desktop", test))]
fn pill_bounds(
    area: windows_sys::Win32::Foundation::RECT,
    logical_width: i32,
    dpi: i32,
) -> (i32, i32, i32, i32) {
    let scaled = |n| (n * dpi + 48) / 96;
    let w = scaled(logical_width);
    let h = scaled(36);
    let x = area.left + (area.right - area.left - w) / 2;
    (x, area.bottom - h - scaled(24), w, h)
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_callback_forwards_right_click_to_the_menu_pump() {
        use super::*;
        // Use a private window without registering a notification icon or hooks.
        unsafe {
            let name = wide("Caelum.TrayCallbackTest");
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let window = CreateWindowExW(
                0,
                name.as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                class.hInstance,
                null(),
            );
            assert!(!window.is_null());
            for event in [WM_RBUTTONUP, WM_CONTEXTMENU, WM_LBUTTONUP] {
                SendMessageW(window, MENU, 1, event as isize);
                let mut msg = MSG::default();
                assert_ne!(
                    PeekMessageW(&mut msg, window, TRAY_CLICK, TRAY_CLICK, PM_REMOVE),
                    0,
                    "tray event {event:#x} never reached the pump"
                );
                assert_eq!(msg.lParam, event as isize);
            }
            DestroyWindow(window);
            UnregisterClassW(name.as_ptr(), class.hInstance);
        }
    }

    #[test]
    fn desktop_centers_with_frame_and_fits_scaled_work_area() {
        let area = super::RECT {
            left: -1920,
            top: 40,
            right: 0,
            bottom: 1080,
        };
        assert_eq!(
            super::desktop_bounds(area, 96, (16, 40)),
            (-1448, 180, 976, 760)
        );
        assert_eq!(
            super::desktop_bounds(area, 144, (24, 60)),
            (-1692, 40, 1464, 1040)
        );
    }

    #[test]
    fn all_tray_marks_make_native_icons_without_registering_a_tray() {
        for mark in [
            super::Mark::Brand,
            super::Mark::Recording,
            super::Mark::Paused,
            super::Mark::Error,
        ] {
            let icon = super::tray_icon(mark);
            assert!(!icon.is_null());
            assert_ne!(unsafe { super::DestroyIcon(icon) }, 0);
        }
    }
    use super::*;
    #[test]
    fn pill_respects_the_target_monitors_work_area_and_dpi() {
        let area = windows_sys::Win32::Foundation::RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1040,
        };
        assert_eq!(pill_bounds(area, 140, 120), (-1048, 965, 175, 45));
        assert_eq!(pill_bounds(area, 184, 144), (-1098, 950, 276, 54));
    }
    #[test]
    fn shortcuts_accept_physical_modifiers_and_windows_function_keys() {
        let c = Chord::parse("CTRL + SUPER").unwrap();
        assert_eq!(c.key, None);
        assert_eq!(c.groups[1], [VK_LWIN, VK_RWIN]);
        let c = Chord::parse("SUPER + ALT + F24").unwrap();
        assert_eq!((c.modifiers, c.key), (MOD_WIN | MOD_ALT, Some(VK_F24)));
        assert!(Chord::parse("CTRL + F25").is_err());
        assert!(Chord::parse("CTRL + X + Q").is_err());
    }
    #[test]
    fn test_profiles_cannot_change_login() {
        let temp = tempfile::tempdir().unwrap();
        let p = Profile::open(Some(temp.path().into())).unwrap();
        assert!(set_autostart(&p, true).is_err());
        assert!(set_autostart(&p, false).is_err());
        assert!(!autostart(&p));
    }
}
