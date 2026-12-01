"""Windows keyboard delivery for editors that do not implement EM_REPLACESEL."""

import ctypes
import time
from ctypes import wintypes
from functools import cache
from pathlib import Path

import comtypes
import pywintypes
import win32api
import win32gui
from comtypes.client import CreateObject, GetModule


# INPUT's union is sized for its largest member, MOUSEINPUT, even for keyboard events.
class MouseInput(ctypes.Structure):
    _fields_ = [("dx", wintypes.LONG), ("dy", wintypes.LONG), ("data", wintypes.DWORD),
                ("flags", wintypes.DWORD), ("time", wintypes.DWORD), ("extra", ctypes.c_size_t)]


class KeyboardInput(ctypes.Structure):
    _fields_ = [("vk", wintypes.WORD), ("scan", wintypes.WORD), ("flags", wintypes.DWORD),
                ("time", wintypes.DWORD), ("extra", ctypes.c_size_t)]


class InputData(ctypes.Union):
    _fields_ = [("key", KeyboardInput), ("mouse", MouseInput)]


class Input(ctypes.Structure):
    _fields_ = [("type", wintypes.DWORD), ("data", InputData)]


@cache
def automation_types():
    return GetModule(str(Path(win32api.GetSystemDirectory()) / "UIAutomationCore.dll"))


def observe_focus(on_change, stopped):
    # Keep browser accessibility active before the user chooses a field. Some
    # providers initially report only their document if first contacted at key-down.
    comtypes.CoInitializeEx(comtypes.COINIT_MULTITHREADED)
    try:
        uia = automation_types()

        class FocusHandler(comtypes.COMObject):
            _com_interfaces_ = [uia.IUIAutomationFocusChangedEventHandler]

            def HandleFocusChangedEvent(self, sender):
                try:
                    identity = tuple(sender.GetCachedPropertyValue(30000)) if sender else None
                except (comtypes.COMError, TypeError, ValueError):
                    identity = None
                on_change(identity)

        client = CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
        handler = FocusHandler()
        cache_request = client.CreateCacheRequest()
        cache_request.AddProperty(30000)  # UIA_RuntimeIdPropertyId
        client.AddFocusChangedEventHandler(cache_request, handler)
        try:
            try:
                client.GetFocusedElement()
            except comtypes.COMError:
                pass  # The foreground app may still be starting.
            stopped.wait()
        finally:
            client.RemoveFocusChangedEventHandler(handler)
    finally:
        comtypes.CoUninitialize()


def editable_caret(element):
    if not element.CurrentHasKeyboardFocus or not element.GetCurrentPropertyValue(30119):
        return False
    pattern = element.GetCurrentPattern(10024)  # UIA_TextPattern2Id
    if not pattern:
        return False
    active, caret = pattern.QueryInterface(automation_types().IUIAutomationTextPattern2).GetCaretRange()
    return bool(active and caret and caret.GetAttributeValue(40015) is False)  # UIA_IsReadOnlyAttributeId


def field_id(element):
    if not element or element.CurrentIsPassword or not element.CurrentIsEnabled:
        return None
    # UI Automation control type and property identifiers from UIAutomationClient.h.
    edit, document = 50004, 50030
    value_available, value_readonly, text_edit_available = 30043, 30046, 30149
    if element.CurrentClassName != "TermControl":
        # Chromium/Electron and Firefox can share one HWND across many distinct fields.
        kind = element.CurrentControlType
        # Chromium exposes a contenteditable div as Group with TextEditPattern.
        # A plain web document or group can expose TextPattern for reading.
        rich_editor = element.GetCurrentPropertyValue(text_edit_available)
        if kind == 50026 and not rich_editor and element.GetCurrentPropertyValue(30119):
            rich_editor = editable_caret(element)
        if kind not in (edit, document) and not rich_editor:
            return None
        if element.GetCurrentPropertyValue(value_available):
            if element.GetCurrentPropertyValue(value_readonly):
                return None
        elif kind != edit and not rich_editor:
            return None
    return tuple(element.GetRuntimeId() or ()) or None


def renderer_field(client, top):
    # A Chromium-based browser can expose its outer ContentsWebView as focused,
    # while a distinct child renderer owns the actual editable DOM element.
    renderers = []

    def collect(window, _):
        if win32gui.IsWindowVisible(window) and win32gui.GetClassName(window) == "Chrome_RenderWidgetHostHWND":
            renderers.append(window)

    win32gui.EnumChildWindows(top, collect, None)
    focused = client.CreatePropertyCondition(30008, True)  # UIA_HasKeyboardFocusPropertyId
    matches = set()
    # Some Chromium window implementations expose the DOM directly below the
    # browser HWND without creating a visible renderer child HWND.
    for window in renderers or [top]:
        root = client.ElementFromHandle(window)
        elements = root.FindAll(4, focused)  # TreeScope_Descendants of this renderer
        for index in range(elements.Length):
            element = elements.GetElement(index)
            if element.CurrentIsOffscreen:
                continue
            identity = field_id(element)
            if not identity:
                return None
            matches.add(identity)
    return matches.pop() if len(matches) == 1 else None


def focused_field(*, top, wait_for_tree=False):
    # Run UI Automation off the HUD's message thread. Only the identity crosses apartments.
    comtypes.CoInitializeEx(comtypes.COINIT_MULTITHREADED)
    try:
        uia = automation_types()
        client = CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
        try:
            # A renderer can briefly revert to its outer wrapper even after capture.
            deadline = time.monotonic() + (2.5 if wait_for_tree else 0.4)
            pending_group = None
            while top and top == win32gui.GetForegroundWindow():
                element = client.GetFocusedElement()
                if not element or element.CurrentIsPassword or not element.CurrentIsEnabled:
                    return None
                if pending_group and tuple(element.GetRuntimeId() or ()) != pending_group:
                    return None
                field = field_id(element)
                host = element.CurrentClassName
                browser_host = host == "ContentsWebView" or host.startswith("Chrome_WidgetWin_")
                if not field and browser_host:
                    field = renderer_field(client, top)
                if field:
                    return field
                kind = element.CurrentControlType
                # Gecko can publish the focused group before its writable caret,
                # or briefly return the enclosing document during initialization.
                gecko_editor = kind in (50026, 50030) and win32gui.GetClassName(top) == "MozillaWindowClass"
                if gecko_editor and kind == 50026:
                    pending_group = tuple(element.GetRuntimeId() or ())
                    if not pending_group:
                        return None
                if not (browser_host or gecko_editor or kind in (50032, 50033)):
                    return None
                if time.monotonic() >= deadline:
                    return None
                time.sleep(0.04)
            return None
        finally:
            del client
    except (comtypes.COMError, OSError, ValueError, pywintypes.error):
        return None
    finally:
        comtypes.CoUninitialize()


def send_character(character):
    units = memoryview(character.encode("utf-16-le")).cast("H")
    events = (Input * (2 * len(units)))()
    for index, unit in enumerate(units):
        for release in (0, 1):
            event = events[2 * index + release]
            event.type = 1  # INPUT_KEYBOARD
            event.data.key.scan = unit
            event.data.key.flags = 0x0004 | (0x0002 if release else 0)  # UNICODE, KEYUP
    sent = ctypes.windll.user32.SendInput(len(events), events, ctypes.sizeof(Input))
    if sent and sent != len(events):
        raise RuntimeError("Windows accepted only part of a character")
    return sent == len(events)


def paste_shortcut():
    # A single paste gesture lets the target handle newlines as pasted text.
    # Keep a physically held modifier from changing the meaning of the gesture.
    if any(win32api.GetAsyncKeyState(key) & 0x8000 for key in (0x10, 0x11, 0x12, 0x5B, 0x5C)):
        return False
    events = (Input * 4)()
    for event, (vk, flags) in zip(events, ((0x11, 0), (0x56, 0), (0x56, 2), (0x11, 2)), strict=True):
        event.type = 1
        event.data.key.vk = vk
        event.data.key.flags = flags
    sent = ctypes.windll.user32.SendInput(len(events), events, ctypes.sizeof(Input))
    if 0 < sent < len(events):
        # Release only the synthetic keys that Windows accepted as down.
        if sent == 2:
            win32api.keybd_event(0x56, 0, 2, 0)
        win32api.keybd_event(0x11, 0, 2, 0)
    return sent == len(events)
