"""Windows desktop adapter. The control endpoint never leaves the sidecar process."""

import asyncio
import ctypes
import threading
import time
from contextlib import suppress
from ctypes import wintypes
from types import SimpleNamespace

import pywintypes
import win32api
import win32clipboard
import win32con
import win32gui
import win32process

from .desktop_services import SettingsBusy
from .hud import ERRORS, LABELS, presentation
from .keyboard_text import can_type_text, terminal_paste_text

endpoint = None
registered = None


class RecordingMedia:
    """Resume only sessions we paused, and only while the same track is paused."""

    def __init__(self):
        self.paused = []

    async def pause(self):
        from winrt.windows.media.control import (
            GlobalSystemMediaTransportControlsSessionManager as Manager,
        )
        from winrt.windows.media.control import (
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        )

        with suppress(OSError, RuntimeError, TimeoutError):
            async with asyncio.timeout(0.8):
                manager = await Manager.request_async()
                for session in manager.get_sessions():
                    if session.get_playback_info().playback_status != Status.PLAYING:
                        continue
                    media = await session.try_get_media_properties_async()
                    if await session.try_pause_async():
                        self.paused.append((session, media.title, media.artist))

    async def resume(self):
        from winrt.windows.media.control import (
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        )

        paused, self.paused = self.paused, []
        for session, title, artist in paused:
            with suppress(OSError, RuntimeError, TimeoutError):
                async with asyncio.timeout(0.4):
                    if session.get_playback_info().playback_status == Status.PAUSED:
                        media = await session.try_get_media_properties_async()
                        if (media.title, media.artist) == (title, artist):
                            await session.try_play_async()


def request(action, **params):
    current = endpoint
    if not current:
        raise FileNotFoundError("Dictation is stopped")
    loop, dispatch = current
    future = asyncio.run_coroutine_threadsafe(dispatch({"action": action, **params}), loop)
    result = future.result(timeout=310 if params.get("config") else 10)
    if "error" in result:
        if result.get("error_code") == "settings_busy":
            raise SettingsBusy(result["error"])
        raise RuntimeError(result["error"])
    return result


def shortcut(value):
    names = {"SUPER": (0x5B, 0x5C), "CTRL": (0x11,), "SHIFT": (0x10,), "ALT": (0x12,),
             "SPACE": (0x20,), **{f"F{i}": (0x6F + i,) for i in range(1, 25)}}
    keys = []
    for key in map(str.strip, value.split("+")):
        if key in names:
            keys.append(names[key])
        elif len(key) == 1 and key.isascii() and key.isalnum():
            keys.append((ord(key),))
        else:
            raise ValueError(f"Unsupported Windows shortcut key: {key}")
    return keys


def reserve(value, hwnd, identifier):
    keys = shortcut(value)
    parts = list(map(str.strip, value.split("+")))
    modifiers = {"ALT": 1, "CTRL": 2, "SHIFT": 4, "SUPER": 8}
    if parts[-1] in modifiers:
        return False  # Modifier-only shortcuts need physical press/release detection.
    mask = sum(modifiers[m] for m in parts[:-1]) | 0x4000  # MOD_NOREPEAT
    if not ctypes.windll.user32.RegisterHotKey(wintypes.HWND(hwnd), identifier, mask, keys[-1][0]):
        raise ValueError("This Windows shortcut is in use. Choose another shortcut.")
    return True


def check_shortcut(value):
    if value != registered and reserve(value, None, 2):
        ctypes.windll.user32.UnregisterHotKey(None, 2)
    return "Windows shortcut is available."


class GuiThreadInfo(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("flags", wintypes.DWORD),
                *((name, wintypes.HWND) for name in ("active", "focus", "capture",
                                                     "menu", "move", "caret")),
                ("rect", wintypes.RECT)]


def terminal_window_class(name):
    return name.casefold() in {"cascadia_hosting_window_class", "consolewindowclass"}


def focused_target():
    top = win32gui.GetForegroundWindow()
    info = GuiThreadInfo()
    info.size = ctypes.sizeof(info)
    try:
        thread, pid = win32process.GetWindowThreadProcessId(top) if top else (0, 0)
    except pywintypes.error:  # The foreground window closed during capture.
        thread, pid = 0, 0
    child = info.focus if thread and ctypes.windll.user32.GetGUIThreadInfo(
        thread, ctypes.byref(info)
    ) else None
    window_class = ""
    if top:
        with suppress(pywintypes.error):
            window_class = win32gui.GetClassName(top)
    # Classic console hosts can own keyboard input without a child focus HWND.
    if top and not child and window_class.casefold() == "consolewindowclass":
        child = top
    terminal = terminal_window_class(window_class)
    if not terminal and child and child != top:
        with suppress(pywintypes.error):
            terminal = terminal_window_class(win32gui.GetClassName(child))
    return SimpleNamespace(
        top=top,
        address=child,
        pid=pid,
        output="",
        terminal=terminal,
    )


def selection_start(window):
    # The packed EM_GETSEL return value overflows at 65,535. Request the full offset.
    offset = wintypes.DWORD()
    win32gui.SendMessageTimeout(window, win32con.EM_GETSEL, ctypes.addressof(offset), 0,
                                win32con.SMTO_ABORTIFHUNG, 300)
    return offset.value


def is_edit_control(name):
    return name == "edit" or name.startswith("richedit")


def replace_selection(text, target):
    window = target.address
    if not window or target != focused_target():
        return False
    name = win32gui.GetClassName(window).lower()
    if not is_edit_control(name):
        return False
    style = win32gui.GetWindowLong(window, win32con.GWL_STYLE)
    if style & win32con.ES_READONLY or not win32gui.IsWindowEnabled(window):
        return False
    if not text.isascii() and not ctypes.windll.user32.IsWindowUnicode(wintypes.HWND(window)):
        return False
    start = selection_start(window)
    lines = text.replace("\r\n", "\n")
    native_text = lines.replace("\n", "\r\n")
    if target != focused_target():
        return False
    # EM_REPLACESEL is a system-marshalled Unicode message addressed to one edit control.
    win32gui.SendMessageTimeout(window, win32con.EM_REPLACESEL, True, native_text,
                                win32con.SMTO_ABORTIFHUNG, 300)
    # A restricted field can silently truncate a successful dispatch. Modern RichEdit
    # counts a paragraph break as one UTF-16 code unit, classic Edit and RichEdit 1.0 as two.
    positions = native_text if name in ("edit", "richedit") else lines
    expected = start + len(positions.encode("utf-16-le")) // 2
    try:
        if selection_start(window) == expected:
            return True
    except pywintypes.error:
        pass
    raise RuntimeError("The field did not confirm full insertion")


class Bindings:
    mode = "native"

    def __init__(self, hotkey, recording_mode):
        # Initialize the automation module on the service thread before its first shortcut.
        from . import windows_input

        self.keyboard = windows_input
        self.hotkey, self.recording_mode = hotkey, recording_mode
        self.keys = []
        self.keyboard_lookup = None
        self.focus_generation = 0
        self.last_focus_id = None
        self.stop_focus_observer = None

    def focus_changed(self, identity):
        # Providers can announce the same pane repeatedly as its host starts.
        # An unknown identity still invalidates an in-flight field lookup.
        if not identity or identity != self.last_focus_id:
            self.focus_generation += 1
        self.last_focus_id = identity

    @property
    def description(self):
        return self.hotkey

    async def install(self):
        global registered
        self.keys = shortcut(self.hotkey)
        self.reserved = reserve(self.hotkey, self.core.hud.window, 1)
        self.core.hud.presses = 0
        self.stop_focus_observer = threading.Event()
        self.focus_observer = threading.Thread(
            target=self.keyboard.observe_focus, args=(self.focus_changed, self.stop_focus_observer),
            daemon=True, name="Caelum Windows focus",
        )
        self.focus_observer.start()
        registered = self.hotkey

    async def remove(self):
        global registered
        self.clear_keyboard_lookup()
        if self.stop_focus_observer is not None:
            self.stop_focus_observer.set()
            self.stop_focus_observer = None
        if getattr(self, "reserved", False):
            ctypes.windll.user32.UnregisterHotKey(wintypes.HWND(self.core.hud.window), 1)
        self.reserved = False
        registered = None
        self.keys = []

    async def active(self, enabled):
        pass

    async def locked(self):
        # Read the input desktop name; never activate or switch desktops.
        user = ctypes.windll.user32
        user.OpenInputDesktop.restype = wintypes.HANDLE
        desktop = user.OpenInputDesktop(0, False, 1)
        if not desktop:
            return True
        try:
            name = ctypes.create_unicode_buffer(256)
            needed = wintypes.DWORD()
            return not user.GetUserObjectInformationW(
                wintypes.HANDLE(desktop), 2, name, ctypes.sizeof(name), ctypes.byref(needed)
            ) or name.value.casefold() != "default"
        finally:
            user.CloseDesktop(wintypes.HANDLE(desktop))

    async def monitor(self):
        down = escape = False
        last = time.monotonic()
        while True:
            fired = self.core.hud.presses
            self.core.hud.presses = 0
            now = time.monotonic()
            if now - last > 2 and (self.core.capture or self.core.pcm is not None):
                await self.core.handle("cancel")
            last = now
            pressed = bool(self.keys) and all(any(win32api.GetAsyncKeyState(key) & 0x8000
                                                  for key in group) for group in self.keys)
            cancel = bool(win32api.GetAsyncKeyState(win32con.VK_ESCAPE) & 0x8000)
            if cancel and not escape and (self.core.capture or self.core.pcm is not None
                                           or self.core.work and not self.core.work.done()):
                await self.core.handle("cancel")
            elif fired or (not self.reserved and pressed and not down):
                await self.core.handle("toggle" if self.recording_mode == "toggle" else "start")
                if not pressed and self.recording_mode == "hold":
                    await self.core.handle("stop")
            elif down and not pressed and self.recording_mode == "hold":
                await self.core.handle("stop")
            down, escape = pressed, cancel
            last = time.monotonic()
            await asyncio.sleep(0.025)

    def clear_keyboard_lookup(self):
        if self.keyboard_lookup is not None:
            self.keyboard_lookup.cancel()
            self.keyboard_lookup = None

    async def target(self, address=None):
        self.clear_keyboard_lookup()
        self.press_generation = self.focus_generation
        self.clipboard_sequence = win32clipboard.GetClipboardSequenceNumber()
        return focused_target()

    async def remember_field(self, target):
        if not target.address:
            return
        with suppress(pywintypes.error):
            name = win32gui.GetClassName(target.address).lower()
            if not is_edit_control(name):
                # Delivery needs this result; microphone startup and shortcut release do not.
                self.keyboard_lookup = asyncio.create_task(self.identify_field(target, name))

    async def identify_field(self, target, name):
        if name == "consolewindowclass":
            return target.address, True
        if target == focused_target():
            with suppress(pywintypes.error, TimeoutError):
                async with asyncio.timeout(4):
                    field = await asyncio.to_thread(self.keyboard.focused_field, top=target.top, wait_for_tree=True)
                if field and self.press_generation == self.focus_generation and target == focused_target():
                    return field, False
        return None

    async def type_into_field(self, text, target):
        if self.keyboard_lookup is None or not can_type_text(text):
            return False
        identity = await self.keyboard_lookup
        if identity is None:
            return False
        field, console = identity
        modifiers = (win32con.VK_CONTROL, win32con.VK_MENU, win32con.VK_SHIFT,
                     win32con.VK_LWIN, win32con.VK_RWIN)
        sent_any = False
        for character in text:
            # A form can advance to another widget after just one character while
            # both Win32 window handles stay unchanged.
            if not console and await asyncio.to_thread(self.keyboard.focused_field, top=target.top) != field:
                break
            # A focus event can arrive while the UIA worker is returning its snapshot.
            if (self.focus_generation != self.press_generation or target != focused_target()
                    or any(win32api.GetAsyncKeyState(key) & 0x8000 for key in modifiers)
                    or not self.keyboard.send_character(character)):
                break
            sent_any = True
        else:
            return True
        if sent_any:
            raise RuntimeError("Windows typing stopped before the transcript was complete")
        return False

    async def insert(self, text, target, *, auto_copy=True, paste_formatted=False):
        # Native edit controls replace the whole selection in one call. For other
        # fields, use a verified paste gesture after copying the finished result.
        if self.keyboard_lookup is None:
            if auto_copy:
                await self.copy_result(text, self.clipboard_sequence)
            try:
                return replace_selection(text, target)
            except pywintypes.error:
                return False
        if not auto_copy and await self.type_into_field(text, target):
            return True
        if paste_formatted or (auto_copy and can_type_text(text)):
            identity = await self.keyboard_lookup

            async def still_focused():
                if not identity or target != focused_target() or self.press_generation != self.focus_generation:
                    return False
                field, console = identity
                if not console and await asyncio.to_thread(self.keyboard.focused_field, top=target.top) != field:
                    return False
                return self.press_generation == self.focus_generation and target == focused_target()

            if await still_focused():
                _, console = identity
                paste_text = terminal_paste_text(text) if (
                    console or getattr(target, "terminal", False)
                ) else text
                if paste_text is None:
                    if auto_copy:
                        await self.copy_result(text, self.clipboard_sequence)
                    return False
                sequence = await self.copy_result(
                    paste_text, self.clipboard_sequence, for_paste=True
                )
                focused = await still_focused()
                # Check ownership after the last asynchronous focus lookup.
                try:
                    owns_result = (
                        win32clipboard.GetClipboardOwner() == self.core.hud.window
                        and win32clipboard.GetClipboardSequenceNumber() == sequence
                    )
                except pywintypes.error:
                    owns_result = False
                if not owns_result:
                    raise RuntimeError("Clipboard changed or unavailable")
                return focused and self.keyboard.paste_shortcut()
        if auto_copy:
            await self.copy_result(text, self.clipboard_sequence)
        return False

    async def copy_result(self, text, expected_sequence=None, *, for_paste=False):
        # Explicit Retry authorizes copying over the clipboard as it is now.
        if expected_sequence is None:
            expected_sequence = win32clipboard.GetClipboardSequenceNumber()
        for attempt in range(6):
            try:
                win32clipboard.OpenClipboard(self.core.hud.window)
                break
            except pywintypes.error:
                if attempt == 5:
                    raise RuntimeError("Clipboard is busy") from None
                await asyncio.sleep(0.025)
        try:
            # Check while holding the clipboard, including after any busy retries.
            try:
                current = win32clipboard.GetClipboardSequenceNumber()
                # A new window station also reports zero for its untouched, empty clipboard.
                if current != expected_sequence or (not current and win32clipboard.EnumClipboardFormats(0)):
                    raise RuntimeError("Clipboard changed or unavailable")
                win32clipboard.EmptyClipboard()
                win32clipboard.SetClipboardText(text, win32con.CF_UNICODETEXT)
            finally:
                win32clipboard.CloseClipboard()
            if for_paste:
                # Closing the write can publish additional synthesized clipboard formats.
                return win32clipboard.GetClipboardSequenceNumber()
        except pywintypes.error:
            raise RuntimeError("Clipboard unavailable") from None


class HUD:
    process = None

    def __init__(self, config):
        self.config = config
        self.message = {"state": "hidden"}
        self.timer = None
        self.presses = 0
        self.message_pump = None

    def hotkey(self, *_):
        self.presses += 1
        return 0

    def paint(self, hwnd, *_):
        dc, ps = win32gui.BeginPaint(hwnd)
        brush = win32gui.CreateSolidBrush(win32api.RGB(24, 24, 27))
        try:
            rect = win32gui.GetClientRect(hwnd)
            win32gui.FillRect(dc, rect, brush)
            state = self.message["state"]
            win32gui.SetBkMode(dc, win32con.TRANSPARENT)
            win32gui.SetTextColor(dc, 0xFFFFFF if self.config.high_contrast else 0xEFEDED)
            if state in ("recording", "listening"):
                label = "×                       ✓"
                for i, level in enumerate(self.message["history"][2:15]):
                    half = 2 + int(10 * level)
                    x = 40 + 5 * i
                    win32gui.FillRect(dc, (x, 18-half, x+2, 18+half),
                                      win32gui.GetStockObject(win32con.WHITE_BRUSH))
            elif state == "error" and self.message.get("error_code") == "clipboard":
                label = "Retry to copy     ·     Cancel"
            else:
                label = ERRORS.get(self.message.get("error_code"), LABELS.get(state, state))
            win32gui.DrawText(dc, label, -1, rect,
                              win32con.DT_CENTER | win32con.DT_VCENTER | win32con.DT_SINGLELINE)
        finally:
            win32gui.DeleteObject(brush)
            win32gui.EndPaint(hwnd, ps)
        return 0

    def click(self, hwnd, msg, wp, lp):
        actions = presentation(self.message["state"])["actions"]
        if actions and endpoint:
            right = (lp & 0xFFFF) >= win32gui.GetClientRect(hwnd)[2] // 2
            asyncio.create_task(endpoint[1]({"action": actions[int(right)]}))
        return 0

    async def start(self):
        style = win32con.WS_EX_TOOLWINDOW | win32con.WS_EX_NOACTIVATE | win32con.WS_EX_TOPMOST
        cls = win32gui.WNDCLASS()
        cls.lpszClassName = "CaelumRecordingPill"
        cls.hInstance = win32api.GetModuleHandle(None)
        cls.lpfnWndProc = {win32con.WM_HOTKEY: self.hotkey, win32con.WM_PAINT: self.paint, win32con.WM_LBUTTONUP: self.click,
                           win32con.WM_MOUSEACTIVATE: lambda *_: win32con.MA_NOACTIVATE}
        self.atom = win32gui.RegisterClass(cls)
        self.window = win32gui.CreateWindowEx(style, self.atom, "Caelum", win32con.WS_POPUP,
                                              0, 0, 184, 36, 0, 0, cls.hInstance, None)
        self.width = 0
        self.pump_messages()

    def pump_messages(self):
        # UI Automation can synchronously message the HUD thread while the
        # shortcut handler awaits a worker. Keep servicing that thread during capture.
        win32gui.PumpWaitingMessages()
        self.message_pump = asyncio.get_running_loop().call_later(0.025, self.pump_messages)

    async def emit(self, message):
        if self.timer:
            self.timer.cancel()
        state = message["state"]
        self.message = message
        if state == "hidden":
            win32gui.ShowWindow(self.window, win32con.SW_HIDE)
            return
        layout = presentation(state)
        width = layout["width"]
        if width != self.width:
            ctypes.windll.gdi32.CreateRoundRectRgn.restype = wintypes.HANDLE
            region = ctypes.windll.gdi32.CreateRoundRectRgn(0, 0, width+1, 37, 36, 36)
            ctypes.windll.user32.SetWindowRgn(wintypes.HWND(self.window), wintypes.HANDLE(region), True)
            self.width = width
        monitor = win32api.MonitorFromWindow(win32gui.GetForegroundWindow(), win32con.MONITOR_DEFAULTTONEAREST)
        left, _, right, bottom = win32api.GetMonitorInfo(monitor)["Work"]
        win32gui.SetWindowPos(self.window, win32con.HWND_TOPMOST, (left + right - width) // 2,
                              bottom - 60, width, 36, win32con.SWP_NOACTIVATE | win32con.SWP_SHOWWINDOW)
        win32gui.InvalidateRect(self.window, None, False)
        if layout["dwell"] is not None:
            self.timer = asyncio.get_running_loop().call_later(
                layout["dwell"], win32gui.ShowWindow, self.window, win32con.SW_HIDE)

    async def close(self):
        if self.message_pump:
            self.message_pump.cancel()
        if getattr(self, "timer", None):
            self.timer.cancel()
        if getattr(self, "window", None):
            win32gui.DestroyWindow(self.window)
        if getattr(self, "atom", None):
            win32gui.UnregisterClass(self.atom, win32api.GetModuleHandle(None))
