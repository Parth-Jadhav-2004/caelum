"""Windows keyboard delivery for editors that do not implement EM_REPLACESEL."""

import ctypes
import time
from ctypes import wintypes
from functools import cache
from pathlib import Path

import comtypes
import win32api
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
        if kind not in (edit, document) and not rich_editor:
            return None
        if element.GetCurrentPropertyValue(value_available):
            if element.GetCurrentPropertyValue(value_readonly):
                return None
        elif kind != edit and not rich_editor:
            return None
    return tuple(element.GetRuntimeId() or ()) or None


def focused_field(*, wait_for_tree=False):
    # Run UI Automation off the HUD's message thread. Only the identity crosses apartments.
    comtypes.CoInitializeEx(comtypes.COINIT_MULTITHREADED)
    try:
        uia = automation_types()
        client = CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
        try:
            element = client.GetFocusedElement()
            field = field_id(element)
            if field or not wait_for_tree:
                return field
            # On its first UIA request a browser may expose only its host pane
            # until the renderer publishes the focused widget. Keep the client
            # connected during that transition. Never retry a rejected widget.
            deadline = time.monotonic() + 0.8
            last_input = win32api.GetLastInputInfo()
            while (element and element.CurrentControlType in (50032, 50033)
                   and element.CurrentIsEnabled and not element.CurrentIsPassword
                   and time.monotonic() < deadline):
                time.sleep(0.04)
                element = client.GetFocusedElement()
                field = field_id(element)
                if win32api.GetLastInputInfo() != last_input:
                    return None
                if field:
                    return field
            return None
        finally:
            del client
    except (comtypes.COMError, OSError, ValueError):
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
