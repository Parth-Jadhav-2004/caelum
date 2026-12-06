"""Desktop-neutral Linux recording with the optional GlobalShortcuts portal.

Delivery targets the original editable accessibility object when available.
"""

import asyncio
import os
import re
import uuid
from contextlib import suppress

from dbus_next import Message, MessageType, Variant
from dbus_next.aio import MessageBus
from dbus_next.errors import AuthError, DBusError, InvalidAddressError

from .config import resolve_backend
from .keyboard_text import terminal_paste_text
from .launcher import APP_ID
from .linux import Target, command, terminal_window

PORTAL = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
SHORTCUTS = "org.freedesktop.portal.GlobalShortcuts"


def backend_name(config):
    return resolve_backend(config.app.backend)


async def session_locked():
    session = os.environ.get("XDG_SESSION_ID") or "auto"
    value = await command("loginctl", "show-session", session, "-p", "LockedHint", "--value")
    if value not in ("yes", "no"):
        raise RuntimeError("Cannot establish desktop session lock state; run caelum doctor")
    return value == "yes"


async def copy_private_result(text):
    """Clipboard delivery without a transcript file or diagnostic payload."""
    # Clipboard helpers may fork to serve the selection after their parent exits.
    # An inherited stdout pipe would keep communicate() waiting for that child.
    if os.environ.get("WAYLAND_DISPLAY"):
        await command("wl-copy", "--type", "text/plain;charset=utf-8", data=text.encode(), capture_output=False)
    elif os.environ.get("DISPLAY"):
        await command("xclip", "-selection", "clipboard", data=text.encode(), capture_output=False)
    else:
        raise RuntimeError("Clipboard unavailable; open a desktop session")


def portal_trigger(hotkey):
    parts = [part.strip() for part in hotkey.split("+")]
    names = {"SUPER": "LOGO", "CTRL": "CTRL", "ALT": "ALT", "SHIFT": "SHIFT"}
    if parts[-1] in names:
        # The XDG shortcut specification requires a non-modifier key.
        return None
    return "+".join([*(names[part] for part in parts[:-1]), parts[-1]])


class Bindings:
    save_only = True

    def __init__(self, hotkey, recording_mode="hold"):
        self.hotkey = hotkey
        self.recording_mode = recording_mode
        self.installed = False
        self.bus = None
        self.session = None
        self.core = None
        self.mode = "pending"
        self.description = "Waiting for desktop shortcut approval. You can use Record / Finish recording."
        self.pending = {}
        self.events = asyncio.Queue()
        self.responses = {}
        self.owner = None
        self.request_paths = set()

    async def locked(self):
        return await session_locked()

    async def target(self, address=None):
        target = Target("", -1, -1, "")
        if os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY"):
            with suppress(OSError, RuntimeError, TimeoutError):
                window = await command("xdotool", "getwindowfocus")
                if window.isdecimal():
                    target.address = window
                    with suppress(OSError, RuntimeError, TimeoutError):
                        pid = await command("xdotool", "getwindowpid", window)
                        target.pid = int(pid) if pid.isdecimal() else -1
                    # WM_CLASS contains the instance first and the application class second.
                    prop = await command("xprop", "-id", window, "-notype", "-f", "WM_CLASS", "8s",
                                         r" = $1\n", "WM_CLASS")
                    if match := re.fullmatch(r'WM_CLASS = "([\w.-]+)"', prop):
                        app_id = match[1].lower()
                        target.terminal = terminal_window(app_id)
                        target.self_window = app_id in {APP_ID.lower(), "caelum-desktop", "caelum"}
        return target

    copy_result = staticmethod(copy_private_result)

    async def insert(self, text, target, *, paste_formatted=None):
        from .field_input import insert_field

        can_paste = paste_formatted is not False and target.address and not os.environ.get("WAYLAND_DISPLAY")
        paste_text = terminal_paste_text(text) if can_paste and target.terminal else text
        if await insert_field(text, target.field):
            with suppress(OSError, RuntimeError, TimeoutError):
                await self.copy_result(text)
            return True
        if not can_paste or paste_text is None:
            return False
        # Address the X11 window captured at shortcut press.
        async def still_focused():
            return await target.same_paste_field() and await command("xdotool", "getwindowfocus") == target.address

        try:
            if not await still_focused():
                return False
            await self.copy_result(paste_text)
            if not await still_focused():
                return False
            chord = "ctrl+shift+v" if target.terminal else "ctrl+v"
            await command("xdotool", "key", "--window", target.address, chord)
            return True
        except (OSError, RuntimeError, TimeoutError):
            return False

    async def call(self, interface, member, signature="", body=None, path=PATH, destination=PORTAL):
        reply = await self.bus.call(
            Message(
                destination=destination,
                path=path,
                interface=interface,
                member=member,
                signature=signature,
                body=body or [],
            )
        )
        if reply.message_type == MessageType.ERROR:
            raise RuntimeError(f"Desktop portal {member} unavailable")
        return reply.body

    def signal(self, message):
        if message.message_type != MessageType.SIGNAL or message.sender != self.owner:
            return
        if message.interface == "org.freedesktop.portal.Request" and message.member == "Response":
            if message.path in self.request_paths:
                self.responses[message.path] = message.body
                if future := self.pending.get(message.path):
                    if not future.done():
                        future.set_result(message.body)
        elif message.interface == SHORTCUTS and message.path == PATH:
            if message.member in ("Activated", "Deactivated") and len(message.body) >= 2:
                session, shortcut = message.body[:2]
                if session == self.session and shortcut == "dictate":
                    self.events.put_nowait(message.member)
        elif message.interface == "org.freedesktop.portal.Session":
            if message.member == "Closed" and message.path == self.session:
                self.events.put_nowait("Closed")

    async def request(self, member, signature, arguments, options):
        token = "caelum_" + uuid.uuid4().hex
        options["handle_token"] = Variant("s", token)
        sender = self.bus.unique_name[1:].replace(".", "_")
        path = f"/org/freedesktop/portal/desktop/request/{sender}/{token}"
        self.request_paths.add(path)
        future = asyncio.get_running_loop().create_future()
        self.pending[path] = future
        try:
            result = await asyncio.wait_for(
                self.call(SHORTCUTS, member, signature, [*arguments, options]), 5
            )
            if result != [path]:
                raise RuntimeError("Desktop portal returned an unexpected request path")
            response, values = await asyncio.wait_for(future, 60)
            if response:
                raise RuntimeError("Desktop shortcut permission was declined")
            return values
        except BaseException:
            with suppress(Exception):
                await asyncio.wait_for(
                    self.call("org.freedesktop.portal.Request", "Close", path=path), 2
                )
            raise
        finally:
            self.pending.pop(path, None)
            self.responses.pop(path, None)
            self.request_paths.discard(path)

    async def install(self):
        trigger = portal_trigger(self.hotkey)
        if not trigger:
            self.mode = "manual"
            self.description = "Shortcut inactive: choose a non-modifier key or use Record / Finish recording."
            return
        try:
            self.bus = await asyncio.wait_for(MessageBus().connect(), 5)
            # Resolve the unique sender before accepting signals from this service.
            await self.call(
                "org.freedesktop.DBus",
                "StartServiceByName",
                "su",
                [PORTAL, 0],
                path="/org/freedesktop/DBus",
                destination="org.freedesktop.DBus",
            )
            self.owner = (
                await self.call(
                    "org.freedesktop.DBus",
                    "GetNameOwner",
                    "s",
                    [PORTAL],
                    path="/org/freedesktop/DBus",
                    destination="org.freedesktop.DBus",
                )
            )[0]
            self.bus.add_message_handler(self.signal)
            for interface in (
                "org.freedesktop.portal.Request",
                SHORTCUTS,
                "org.freedesktop.portal.Session",
            ):
                await self.call(
                    "org.freedesktop.DBus",
                    "AddMatch",
                    "s",
                    [f"type='signal',sender='{PORTAL}',interface='{interface}'"],
                    path="/org/freedesktop/DBus",
                    destination="org.freedesktop.DBus",
                )
            values = await self.request(
                "CreateSession",
                "a{sv}",
                [],
                {
                    "session_handle_token": Variant("s", "caelum_" + uuid.uuid4().hex),
                },
            )
            self.session = values["session_handle"].value
            values = await self.request(
                "BindShortcuts",
                "oa(sa{sv})sa{sv}",
                [
                    self.session,
                    [
                        [
                            "dictate",
                            {
                                "description": Variant("s", "Hold to dictate in Caelum"),
                                "preferred_trigger": Variant("s", trigger),
                            },
                        ]
                    ],
                    "",
                ],
                {},
            )
            bound = dict(values.get("shortcuts", Variant("a(sa{sv})", [])).value)
            if "dictate" not in bound:
                raise RuntimeError("Desktop did not bind the recording shortcut")
            # preferred_trigger is only a hint; never report it as the desktop's answer.
            description = bound["dictate"].get("trigger_description")
            self.description = (description.value if description else "") or "Assigned by desktop (keys not reported)"
            self.mode = "portal"
            self.installed = True
        except (
            OSError,
            RuntimeError,
            TimeoutError,
            KeyError,
            ValueError,
            AuthError,
            DBusError,
            InvalidAddressError,
        ):
            await self.remove()
            self.description = "Shortcut inactive: the desktop did not register it. Use Record / Finish recording."

    async def active(self, enabled):
        # Escape interception is compositor-specific. Cancel remains available in the app/CLI.
        pass

    async def monitor(self):
        if self.mode != "portal":
            await asyncio.Future()

        async def events():
            token = None
            while True:
                event = await self.events.get()
                if event == "Closed":
                    raise RuntimeError("Desktop shortcut session closed")
                if event == "Activated" and token is None:
                    token = "portal-" + uuid.uuid4().hex
                    await self.core.handle(
                        "toggle" if self.recording_mode == "toggle" else "start", token
                    )
                elif event == "Deactivated" and token is not None:
                    if self.recording_mode == "hold":
                        await self.core.handle("stop", token)
                    token = None

        worker = asyncio.create_task(events())
        disconnected = asyncio.create_task(self.bus.wait_for_disconnect())
        try:
            done, _ = await asyncio.wait(
                [worker, disconnected], return_when=asyncio.FIRST_COMPLETED
            )
            for task in done:
                task.result()
            raise RuntimeError("Desktop shortcut connection closed")
        finally:
            worker.cancel()
            disconnected.cancel()
            await asyncio.gather(worker, disconnected, return_exceptions=True)

    async def remove(self):
        if self.bus:
            if self.session:
                with suppress(Exception):
                    await asyncio.wait_for(
                        self.call("org.freedesktop.portal.Session", "Close", path=self.session), 2
                    )
            self.bus.remove_message_handler(self.signal)
            self.bus.disconnect()
        self.session = self.bus = None
        self.installed = False
        self.mode = "manual"


class HUD:
    """Notifications report transitions without creating a focus-taking overlay."""

    process = None

    def __init__(self, config):
        self.last = None
        self.notification_id = "0"

    async def start(self):
        pass

    async def emit(self, message):
        state = message["state"]
        phase = "recording" if state in ("starting", "listening", "recording") else state
        previous = self.last
        if phase == previous:
            return
        self.last = phase
        # Clearing model feedback is not a recording cancellation.
        if phase == "hidden" and previous and previous.startswith("model_"):
            return
        labels = {
            "model_downloading": "Downloading speech model",
            "model_stalled": "Model download stalled",
            "model_loading": "Loading speech model",
            "model_ready": "Speech model ready",
            "model_failed": "Speech model failed; open Settings",
            "recording": "Recording. Release your shortcut or choose Finish recording in Caelum.",
            "processing": "Processing dictation…",
            "loading": "Getting ready…",
            "missing_model": "Speech model not downloaded. Open Caelum.",
            "success_fallback_online": "Done · used Online",
            "success_fallback_local": "Done · used this computer",
            "refining": "Cleaning up your words…",
            "success": "Dictation inserted.",
            "unrefined": "Dictation inserted.",
            "saved": "Dictation saved. Open Caelum and choose Copy text, then paste where you want.",
            "ready_to_copy": "Text wasn’t inserted. You can view the transcript on Home.",
            "error": "Dictation failed. Retry or cancel in Caelum.",
            "no_speech": "No speech detected.",
            "empty_result": "Cleanup removed all the dictated text.",
            "hidden": "Recording cancelled.",
        }
        if text := labels.get(phase):
            with suppress(OSError, RuntimeError, TimeoutError):
                result = await command(
                    "notify-send",
                    "--app-name=Caelum",
                    "--print-id",
                    f"--replace-id={self.notification_id}",
                    f"--expire-time={0 if phase == 'recording' else 5000}",
                    "Caelum",
                    text,
                )
                if result.isdigit():
                    self.notification_id = result

    async def close(self):
        pass
