//! Capture identity before recording. UI Automation runs in its own MTA so a
//! slow app cannot delay opening the microphone or block the GPUI dispatcher.
use super::{FOCUS, OWNER, down, wide};
use crate::{
    platform::paste_text,
    session::{Desktop, Destination, Media},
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
    Foundation::{GlobalFree, HWND},
    System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT, StationsAndDesktops::*},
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
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let lookup = if focus.edit() || focus.console() {
            None
        } else {
            Some(lookup(focus.top, generation, true))
        };
        Some(Box::new(Target {
            focus,
            sequence,
            generation,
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
    sequence: u32,
    generation: u64,
    lookup: Option<Receiver<Option<Vec<i32>>>>,
}
impl Target {
    fn current(&self) -> bool {
        FOCUS.load(Ordering::Acquire) == self.generation
            && focused().as_ref() == Some(&self.focus)
            && !locked()
    }
    fn same_field(&self, field: &Option<Vec<i32>>) -> bool {
        if !self.current() {
            return false;
        }
        if self.focus.console() {
            return true;
        }
        if field.is_none() {
            return false;
        }
        let next = lookup(self.focus.top, self.generation, false)
            .recv_timeout(Duration::from_millis(700))
            .ok()
            .flatten();
        next.as_ref() == field.as_ref() && self.current()
    }
    fn replace(&self, text: &str) -> bool {
        replace_edit(self.focus.child as HWND, &self.focus.class, text, || {
            self.current()
        })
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
    fn insert(&self, text: &str, allow_layout: bool) -> bool {
        if !self.current() || text.contains('\0') {
            return false;
        }
        if self.focus.edit() {
            if self.replace(text) {
                let _ = copy_expected(text, self.sequence);
                return true;
            }
            return false;
        }
        let Some(content) = paste_text(text, self.focus.terminal, allow_layout) else {
            return false;
        };
        let identity = self
            .lookup
            .as_ref()
            .and_then(|rx| rx.recv_timeout(Duration::from_secs(3)).ok().flatten());
        if !self.same_field(&identity) {
            return false;
        }
        let Some(sequence) = copy_expected(&content, self.sequence) else {
            return false;
        };
        if !self.same_field(&identity) {
            return false;
        }
        unsafe {
            if GetClipboardOwner() != OWNER.load(Ordering::Acquire) as HWND
                || GetClipboardSequenceNumber() != sequence
            {
                return false;
            }
            if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
                .into_iter()
                .any(down)
            {
                return false;
            }
            let keys = [
                (VK_CONTROL, 0),
                (VK_V, 0),
                (VK_V, KEYEVENTF_KEYUP),
                (VK_CONTROL, KEYEVENTF_KEYUP),
            ]
            .map(|(key, flags)| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: key,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            });
            let count = SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32);
            if count > 0 && count < 4 {
                // Never replay the paste. Release any keys left held.
                let i = if count == 2 { 2 } else { 3 };
                SendInput(
                    (4 - i) as u32,
                    keys[i..].as_ptr(),
                    size_of::<INPUT>() as i32,
                );
            }
            count == 4
        }
    }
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
pub fn copy(text: &str) -> bool {
    !locked() && copy_expected(text, unsafe { GetClipboardSequenceNumber() }).is_some()
}
fn copy_expected(text: &str, expected: u32) -> Option<u32> {
    let owner = OWNER.load(Ordering::Acquire) as HWND;
    if owner.is_null() || text.contains('\0') {
        return None;
    }
    let value = wide(text);
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, value.len() * 2);
        if memory.is_null() {
            return None;
        }
        let dest = GlobalLock(memory);
        if dest.is_null() {
            GlobalFree(memory);
            return None;
        }
        std::ptr::copy_nonoverlapping(value.as_ptr(), dest.cast::<u16>(), value.len());
        GlobalUnlock(memory);
        for _ in 0..6 {
            if OpenClipboard(owner) != 0 {
                let sequence = GetClipboardSequenceNumber();
                let ok = sequence == expected
                    && (sequence != 0 || EnumClipboardFormats(0) == 0)
                    && EmptyClipboard() != 0
                    && !SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null();
                CloseClipboard();
                if ok {
                    return Some(GetClipboardSequenceNumber());
                }
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        GlobalFree(memory);
    }
    None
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
            let class = el.CurrentClassName().ok()?.to_string();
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
