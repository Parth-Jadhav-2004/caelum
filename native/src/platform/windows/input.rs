//! Capture identity before recording. UI Automation runs in its own MTA so a
//! slow app cannot delay opening the microphone or block the GPUI dispatcher.
use super::{FOCUS, down, wide};
use crate::{
    platform::insertion_text,
    session::{Delivery, Desktop, Destination, Media},
};
use ::windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
    },
    Win32::{
        System::{
            Com::*,
            Ole::*,
            Variant::{VARIANT, VT_BOOL},
        },
        UI::Accessibility::*,
    },
    core::BOOL,
};
use std::{
    ptr::null_mut,
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::StationsAndDesktops::*,
    UI::{
        Controls::{EM_GETSEL, EM_REPLACESEL},
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

pub fn locked() -> bool {
    // A locked session and the secure desktop both deny access to Default.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return true;
        }
        let mut name = [0u16; 128];
        let mut length = 0;
        let ok = GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            256,
            &mut length,
        );
        CloseDesktop(desktop);
        ok == 0
            || !String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(128)])
                .eq_ignore_ascii_case("Default")
    }
}

pub struct Windows;
pub fn desktop() -> Box<dyn Desktop> {
    Box::new(Windows)
}
impl Desktop for Windows {
    fn locked(&self) -> bool {
        locked()
    }
    fn select(&self, _: &str, _: Option<&str>) -> Option<Box<dyn Destination>> {
        let generation = FOCUS.load(Ordering::Acquire);
        let focus = focused()?;
        if focus.pid == std::process::id() {
            return None;
        }
        let lookup = if focus.edit() || focus.console() {
            None
        } else {
            Some(lookup(focus.top, generation, true))
        };
        Some(Box::new(Target {
            focus,
            original_generation: generation,
            identity: None,
            lookup,
        }))
    }
    fn pause_media(&self) -> Option<Box<dyn Media>> {
        let (stop, rx) = mpsc::channel();
        thread::spawn(move || {
            let Ok(_apartment) = Apartment::init() else {
                return;
            };
            let _ = pause(rx);
        });
        Some(Box::new(Resume { _stop: stop }))
    }
}
struct Resume {
    _stop: mpsc::Sender<()>,
}
impl Media for Resume {}
fn pause(rx: Receiver<()>) -> ::windows::core::Result<()> {
    let sessions = Manager::RequestAsync()?.join()?.GetSessions()?;
    let mut paused = Vec::new();
    for i in 0..sessions.Size()? {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        if session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .ok()
            != Some(Playback::Playing)
        {
            continue;
        }
        let Ok(track) = session.TryGetMediaPropertiesAsync().and_then(|p| p.join()) else {
            continue;
        };
        let (Ok(title), Ok(artist)) = (track.Title(), track.Artist()) else {
            continue;
        };
        if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            break;
        }
        if session
            .TryPauseAsync()
            .and_then(|p| p.join())
            .unwrap_or(false)
        {
            paused.push((session, title, artist));
        }
    }
    let _ = rx.recv();
    for (session, title, artist) in paused {
        if session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .ok()
            != Some(Playback::Paused)
        {
            continue;
        }
        let Ok(now) = session.TryGetMediaPropertiesAsync().and_then(|p| p.join()) else {
            continue;
        };
        if now.Title().ok() == Some(title) && now.Artist().ok() == Some(artist) {
            let _ = session.TryPlayAsync().and_then(|p| p.join());
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Focus {
    top: usize,
    child: usize,
    pid: u32,
    class: String,
    terminal: bool,
}
impl Focus {
    fn edit(&self) -> bool {
        self.class == "edit" || self.class.starts_with("richedit")
    }
    fn console(&self) -> bool {
        self.class == "consolewindowclass"
    }
}
fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let count = unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), 256) };
    String::from_utf16_lossy(&buffer[..count as usize]).to_ascii_lowercase()
}
fn focused() -> Option<Focus> {
    unsafe {
        let top = GetForegroundWindow();
        if top.is_null() {
            return None;
        }
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(top, &mut pid);
        if tid == 0 || pid == 0 {
            return None;
        }
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if GetGUIThreadInfo(tid, &mut info) == 0 {
            return None;
        }
        let parent = class_name(top);
        let child = if info.hwndFocus.is_null() && parent == "consolewindowclass" {
            top
        } else {
            info.hwndFocus
        };
        if child.is_null() || GetAncestor(child, GA_ROOT) != top {
            return None;
        }
        let class = class_name(child);
        let terminal = [&class, &parent].iter().any(|s| {
            matches!(
                s.as_str(),
                "consolewindowclass"
                    | "cascadia_hosting_window_class"
                    | "virtualconsoleclass"
                    | "mintty"
            )
        });
        Some(Focus {
            top: top as usize,
            child: child as usize,
            pid,
            class,
            terminal,
        })
    }
}

struct Target {
    focus: Focus,
    original_generation: u64,
    identity: Option<Vec<i32>>,
    lookup: Option<Receiver<Option<Vec<i32>>>>,
}
impl Target {
    // A focus change invalidates a check in progress, not the original
    // identity. Recheck the same window, native child and UIA runtime ID.
    fn current(&self, generation: u64) -> bool {
        focused().as_ref() == Some(&self.focus)
            && !locked()
            && FOCUS.load(Ordering::Acquire) == generation
    }
}
fn replace_edit(hwnd: HWND, class: &str, text: &str, still_current: impl FnOnce() -> bool) -> bool {
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        if style & (ES_PASSWORD | ES_READONLY) != 0
            || IsWindowEnabled(hwnd) == 0
            || (!text.is_ascii() && IsWindowUnicode(hwnd) == 0)
        {
            return false;
        }
    }
    let Some(start) = selection(hwnd) else {
        return false;
    };
    let lines = text.replace("\r\n", "\n");
    let value = lines.replace('\n', "\r\n");
    let offsets = if matches!(class, "edit" | "richedit") {
        &value
    } else {
        &lines
    };
    let expected = start.checked_add(offsets.encode_utf16().count() as u32);
    let content = wide(&value);
    if !still_current() {
        return false;
    }
    unsafe {
        if SendMessageTimeoutW(
            hwnd,
            EM_REPLACESEL,
            1,
            content.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            300,
            null_mut(),
        ) == 0
        {
            return false;
        }
    }
    expected.is_some() && selection(hwnd) == expected
}
impl Destination for Target {
    fn insert(&mut self, text: &str) -> Delivery {
        let Some(content) = insertion_text(text, self.focus.terminal) else {
            return Delivery::Failed;
        };
        if let Some(rx) = self.lookup.take() {
            self.identity = rx.recv_timeout(Duration::from_secs(3)).ok().flatten();
            if self.identity.is_none() {
                return Delivery::Failed;
            }
        }
        let generation = FOCUS.load(Ordering::Acquire);
        // A legacy console has no independently verifiable field identity.
        if self.focus.console() && generation != self.original_generation {
            return Delivery::Failed;
        }
        if !self.current(generation) {
            return Delivery::AwaitFocus;
        }
        if self.focus.edit() {
            return Delivery::dispatched(replace_edit(
                self.focus.child as HWND,
                &self.focus.class,
                &content,
                || self.current(generation),
            ));
        }
        if let Some(original) = &self.identity {
            let next = lookup(self.focus.top, generation, false)
                .recv_timeout(Duration::from_millis(700))
                .ok()
                .flatten();
            if next.as_ref() != Some(original) {
                return Delivery::AwaitFocus;
            }
        }
        let keys = unicode_input(&content);
        if !self.current(generation)
            || [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
                .into_iter()
                .any(down)
        {
            return Delivery::AwaitFocus;
        }
        let Ok(count) = u32::try_from(keys.len()) else {
            return Delivery::Failed;
        };
        // Submit once. Replaying a partial batch could duplicate text.
        Delivery::dispatched(unsafe {
            SendInput(count, keys.as_ptr(), size_of::<INPUT>() as i32) == count
        })
    }
}

// VK_PACKET delivers Unicode without translating through the keyboard layout
// or pressing physical Enter, Tab or shortcut keys.
fn unicode_input(text: &str) -> Vec<INPUT> {
    text.replace("\r\n", "\n")
        .encode_utf16()
        .flat_map(|unit| {
            [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wScan: unit,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            })
        })
        .collect()
}

fn selection(hwnd: HWND) -> Option<u32> {
    let mut offset = 0u32;
    (unsafe {
        SendMessageTimeoutW(
            hwnd,
            EM_GETSEL,
            (&mut offset as *mut u32) as usize,
            0,
            SMTO_ABORTIFHUNG,
            300,
            null_mut(),
        )
    } != 0)
        .then_some(offset)
}
pub(super) struct Apartment;
impl Apartment {
    pub(super) fn init() -> ::windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn runtime_id(el: &IUIAutomationElement) -> Option<Vec<i32>> {
    unsafe {
        let array = el.GetRuntimeId().ok()?;
        if array.is_null() {
            return None;
        }
        let read = || {
            if SafeArrayGetDim(array) != 1 || SafeArrayGetElemsize(array) != 4 {
                return None;
            }
            let low = SafeArrayGetLBound(array, 1).ok()?;
            let high = SafeArrayGetUBound(array, 1).ok()?;
            if !(0..256).contains(&high.checked_sub(low)?) {
                return None;
            }
            (low..=high)
                .map(|i| {
                    let mut part = 0i32;
                    SafeArrayGetElement(array, &i, (&mut part as *mut i32).cast()).ok()?;
                    Some(part)
                })
                .collect()
        };
        let id = read();
        let _ = SafeArrayDestroy(array);
        id
    }
}
fn editable(el: &IUIAutomationElement) -> Option<Vec<i32>> {
    unsafe {
        if el.CurrentIsPassword().ok()?.as_bool() || !el.CurrentIsEnabled().ok()?.as_bool() {
            return None;
        }
        if el.CurrentClassName().ok()? == "TermControl" {
            return runtime_id(el);
        }
        let kind = el.CurrentControlType().ok()?;
        let flag = |property| bool::try_from(&el.GetCurrentPropertyValue(property).ok()?).ok();
        let mut rich = flag(UIA_IsTextEditPatternAvailablePropertyId).unwrap_or(false);
        if !rich && kind == UIA_GroupControlTypeId && el.CurrentHasKeyboardFocus().ok()?.as_bool() {
            let pattern: IUIAutomationTextPattern2 =
                el.GetCurrentPatternAs(UIA_TextPattern2Id).ok()?;
            let mut active = BOOL(0);
            let range = pattern.GetCaretRange(&mut active).ok()?;
            let readonly = range.GetAttributeValue(UIA_IsReadOnlyAttributeId).ok()?;
            rich = active.as_bool()
                && readonly.Anonymous.Anonymous.vt == VT_BOOL
                && !bool::try_from(&readonly).ok()?;
        }
        if kind != UIA_EditControlTypeId && kind != UIA_DocumentControlTypeId && !rich {
            return None;
        }
        if flag(UIA_IsValuePatternAvailablePropertyId)? {
            if flag(UIA_ValueIsReadOnlyPropertyId)? {
                return None;
            }
        } else if kind != UIA_EditControlTypeId && !rich {
            return None;
        }
        runtime_id(el)
    }
}
fn renderer(client: &IUIAutomation, top: usize) -> Option<Vec<i32>> {
    unsafe extern "system" fn collect(hwnd: HWND, items: isize) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) != 0 && class_name(hwnd) == "chrome_renderwidgethosthwnd" {
                (*(items as *mut Vec<usize>)).push(hwnd as usize);
            }
        }
        1
    }
    unsafe {
        let mut renders = Vec::<usize>::new();
        EnumChildWindows(
            top as HWND,
            Some(collect),
            (&mut renders as *mut Vec<usize>) as isize,
        );
        if renders.is_empty() {
            renders.push(top);
        }
        let cond = client
            .CreatePropertyCondition(UIA_HasKeyboardFocusPropertyId, &VARIANT::from(true))
            .ok()?;
        let mut field = None;
        for hwnd in renders {
            let root = client
                .ElementFromHandle(::windows::Win32::Foundation::HWND(hwnd as HWND))
                .ok()?;
            let matches = root.FindAll(TreeScope_Descendants, &cond).ok()?;
            let n = matches.Length().ok()?;
            if !(0..=32).contains(&n) {
                return None;
            }
            for i in 0..n {
                let el = matches.GetElement(i).ok()?;
                if el.CurrentIsOffscreen().ok()?.as_bool() {
                    continue;
                }
                let next = editable(&el)?;
                if field.as_ref().is_some_and(|f| f != &next) {
                    return None;
                }
                field = Some(next);
            }
        }
        field
    }
}
fn lookup(top: usize, generation: u64, initial: bool) -> Receiver<Option<Vec<i32>>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(field(top, generation, initial));
    });
    rx
}
fn field(top: usize, generation: u64, initial: bool) -> Option<Vec<i32>> {
    let _apartment = Apartment::init().ok()?;
    unsafe {
        let client: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let deadline = Instant::now() + Duration::from_millis(if initial { 2500 } else { 400 });
        let mut group = None;
        while top == GetForegroundWindow() as usize && FOCUS.load(Ordering::Acquire) == generation {
            let el = client.GetFocusedElement().ok()?;
            if el.CurrentIsPassword().ok()?.as_bool() || !el.CurrentIsEnabled().ok()?.as_bool() {
                return None;
            }
            if group.is_some() && runtime_id(&el) != group {
                return None;
            }
            if let Some(id) = editable(&el) {
                return Some(id);
            }
            let class = String::from_utf16_lossy(&el.CurrentClassName().ok()?);
            let browser = class == "ContentsWebView" || class.starts_with("Chrome_WidgetWin_");
            if browser && let Some(id) = renderer(&client, top) {
                return Some(id);
            }
            let kind = el.CurrentControlType().ok()?;
            let gecko = (kind == UIA_GroupControlTypeId || kind == UIA_DocumentControlTypeId)
                && class_name(top as HWND) == "mozillawindowclass";
            if gecko && kind == UIA_GroupControlTypeId {
                group = Some(runtime_id(&el)?);
            }
            if !(gecko
                || browser
                || kind == UIA_WindowControlTypeId
                || kind == UIA_PaneControlTypeId)
                || Instant::now() >= deadline
            {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Controls::EM_SETSEL;

    // Exercise the real Unicode edit control without displaying a window,
    // claiming foreground focus, registering a shortcut or opening the clipboard.
    struct PrivateEdit(HWND);
    impl PrivateEdit {
        fn new(style: u32) -> Self {
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    wide("EDIT").as_ptr(),
                    wide("before old after").as_ptr(),
                    WS_POPUP | style,
                    0,
                    0,
                    480,
                    120,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            assert!(!hwnd.is_null());
            unsafe {
                SendMessageW(hwnd, EM_SETSEL, 7, 10);
            }
            Self(hwnd)
        }

        fn text(&self) -> String {
            let mut buf = [0u16; 256];
            let len = unsafe { GetWindowTextW(self.0, buf.as_mut_ptr(), buf.len() as i32) };
            String::from_utf16(&buf[..len as usize]).unwrap()
        }
    }
    impl Drop for PrivateEdit {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }

    #[test]
    fn unicode_packets_preserve_surrogates_without_virtual_keys() {
        let keys = unicode_input("A\r\n\u{1f680}\t");
        let mut units = Vec::new();
        let (pairs, rest) = keys.as_chunks::<2>();
        assert!(rest.is_empty());
        for pair in pairs {
            let [press, release] = [0, 1].map(|n| unsafe { pair[n].Anonymous.ki });
            assert_eq!((press.wVk, release.wVk), (0, 0));
            assert_eq!(press.dwFlags, KEYEVENTF_UNICODE);
            assert_eq!(release.dwFlags, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
            assert_eq!(press.wScan, release.wScan);
            units.push(press.wScan);
        }
        assert_eq!(String::from_utf16(&units).unwrap(), "A\n\u{1f680}\t");
    }

    #[test]
    fn unicode_and_newlines_replace_only_the_selected_span() {
        let edit = PrivateEdit::new(ES_MULTILINE as u32);
        let words = "München 👋\n2. Rīga\r\n3. Αθήνα";
        assert!(replace_edit(edit.0, "edit", words, || true));
        assert_eq!(
            edit.text(),
            "before München 👋\r\n2. Rīga\r\n3. Αθήνα after"
        );
    }

    #[test]
    fn a_changed_target_or_protected_field_is_left_alone() {
        for style in [0, ES_PASSWORD as u32, ES_READONLY as u32, WS_DISABLED] {
            let edit = PrivateEdit::new(style);
            assert!(!replace_edit(edit.0, "edit", "replacement", || style != 0));
            assert_eq!(edit.text(), "before old after");
        }
    }
}
