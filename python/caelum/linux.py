"""Native Hyprland Lua bindings and target-addressed paste; no X11 hooks."""

import asyncio
import json
import os
import re
import shlex
import shutil
import signal
import sys
import uuid
from contextlib import suppress
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING

from .keyboard_text import terminal_paste_text
from .launcher import APP_ID

if TYPE_CHECKING:
    from .field_input import Field


async def command(*args, data=None, timeout=3, capture_output=True, interrupt_on_cancel=False):
    process = await asyncio.create_subprocess_exec(
        *map(str, args),
        stdin=asyncio.subprocess.PIPE if data is not None else asyncio.subprocess.DEVNULL,
        stdout=asyncio.subprocess.PIPE if capture_output else asyncio.subprocess.DEVNULL,
        stderr=asyncio.subprocess.DEVNULL,
    )
    try:
        out, _ = await asyncio.wait_for(process.communicate(data), timeout)
    except BaseException:
        if interrupt_on_cancel:
            # notify-send --wait handles SIGINT by closing the notification.
            with suppress(ProcessLookupError, TimeoutError):
                process.send_signal(signal.SIGINT)
                await asyncio.wait_for(process.wait(), 1)
        if process.returncode is None:
            with suppress(ProcessLookupError):
                process.kill()
        await process.wait()
        raise
    if process.returncode:
        raise RuntimeError(f"{Path(args[0]).name} failed")
    return out.decode().strip() if out is not None else ""


async def hypr_json(name):
    return json.loads(await command("hyprctl", "-j", name))


def runtime_dir():
    root = os.environ.get("XDG_RUNTIME_DIR")
    if not root:
        raise RuntimeError("XDG_RUNTIME_DIR is required; run inside your Linux desktop login")
    path = Path(root) / "caelum"
    path.mkdir(mode=0o700, exist_ok=True)
    if path.is_symlink() or path.stat().st_uid != os.getuid():
        raise RuntimeError("Unsafe runtime directory")
    path.chmod(0o700)
    return path


@dataclass
class Target:
    address: str
    pid: int
    monitor: int
    output: str
    terminal: bool = False
    field: "Field | None" = None
    blocked_field: bool = False
    self_window: bool = False
    paste_field: "Field | None" = None

    async def remember_field(self, *, portable=False):
        from .field_input import probe_focused_field

        if self.self_window:
            return
        if portable or (self.address and self.pid > 0):
            probe = await probe_focused_field(self.pid if self.pid > 0 else None)
            self.terminal = self.terminal or probe.terminal
            self.field = None if self.terminal else probe.field
            self.paste_field = probe.paste_field
            self.blocked_field = probe.blocked

    async def same_paste_field(self, *, allow_unidentified=False):
        from .field_input import probe_focused_field

        if self.self_window or self.blocked_field:
            return False
        probe = await probe_focused_field(self.pid if self.pid > 0 else None)
        if probe.blocked or (probe.terminal and not self.terminal):
            return False
        if (probe.field, probe.paste_field) != (self.field, self.paste_field):
            return False
        return bool(self.field or self.paste_field or self.terminal or allow_unidentified)


def terminal_window(app_id):
    name = app_id.lower().split(".")[-1]
    return name in {"terminal", "ghostty", "kitty", "alacritty", "foot", "footclient",
                        "wezterm", "wezterm-gui", "konsole", "ptyxis", "gnome-terminal-server",
                        "xterm", "uxterm", "xfce4-terminal", "tilix"}


async def target_at_press(address=None):
    clients, monitors = await asyncio.gather(hypr_json("clients"), hypr_json("monitors"))
    window = (
        next((w for w in clients if w["address"] == address), {})
        if address
        else await hypr_json("activewindow")
    )
    monitor_id = window.get("monitor", next((m["id"] for m in monitors if m.get("focused")), -1))
    output = next((m["name"] for m in monitors if m["id"] == monitor_id), "")
    tags = window.get("tags", [])
    terminal = terminal_window(window.get("initialClass") or window.get("class", ""))
    terminal = terminal or any(t.rstrip("*") == "terminal" for t in tags)
    pid = window.get("pid", -1)
    dashboard_ids = (APP_ID, "caelum-desktop")
    self_window = (
        window.get("class") in dashboard_ids
        or window.get("initialClass") in dashboard_ids
        or pid == os.getpid()
    )
    return Target(
        window.get("address", ""),
        pid,
        monitor_id,
        output,
        terminal,
        self_window=self_window,
    )


async def same_window(target):
    address = getattr(target, "address", "")
    pid = getattr(target, "pid", -1)
    if not address or pid <= 0:
        return False
    current = await hypr_json("activewindow")
    return current.get("address") == address and current.get("pid") == pid


async def notify(message, actions=False):
    # CLI recovery actions are always available; notification actions are opt-in supported by mako.
    args = ["notify-send", "--app-name=Caelum", "--expire-time=5000"]
    args += ["Caelum", message]
    try:
        await command(*args)
    except (RuntimeError, FileNotFoundError, TimeoutError):
        pass


async def insert(text, target, *, auto_copy=True, paste_formatted=None):
    if paste_formatted:
        from .field_input import insert_field

        if not await same_window(target) or not await target.same_paste_field():
            if auto_copy:
                from .portable import copy_private_result

                await copy_private_result(text)
            return False
        if not auto_copy and target.field and await insert_field(text, target.field):
            return True
    elif paste_formatted is False and auto_copy:
        from .field_input import insert_field
        from .portable import copy_private_result

        await copy_private_result(text)
        return bool(target.field and await same_window(target) and await insert_field(text, target.field))
    elif not auto_copy:
        from .field_input import insert_field, probe_focused_field
        from .wayland_input import type_text

        if not await same_window(target):
            return False
        if getattr(target, "field", None):
            return await insert_field(text, target.field)
        if getattr(target, "blocked_field", False) or getattr(target, "self_window", False):
            return False
        # The window may still be active while a different widget now has focus.
        current = await probe_focused_field(target.pid)
        if current.blocked or current.field is not None or current.paste_field != getattr(target, "paste_field", None):
            return False
        return await type_text(
            text,
            verify_focus=lambda: same_window(target),
        )
    if target.terminal:
        safe_text = terminal_paste_text(text)
        if safe_text is None:
            if auto_copy:
                from .portable import copy_private_result

                await copy_private_result(text)
            return False
        text = safe_text
    await command("wl-copy", "--type", "text/plain;charset=utf-8", data=text.encode(), capture_output=False)
    if not await target.same_paste_field(allow_unidentified=paste_formatted is None):
        return False
    current = await hypr_json("activewindow")
    if (
        not target.address
        or current.get("address") != target.address
        or current.get("pid") != target.pid
    ):
        return False
    if not re.fullmatch(r"0x[0-9a-fA-F]+", target.address):
        return False
    # Addressed dispatch prevents a focus race from pasting into a different app.
    mods, key = ("CTRL SHIFT" if target.terminal else "CTRL"), "V"

    def key_state(state):
        return (
            "hl.dsp.send_key_state({mods="
            + json.dumps(mods)
            + ",key="
            + json.dumps(key)
            + ",state="
            + json.dumps(state)
            + ",window="
            + json.dumps("address:" + target.address)
            + "})"
        )

    down = await command("hyprctl", "dispatch", key_state("down"))
    try:
        await asyncio.sleep(0.05)
    finally:
        # Explicit release runs on cancellation, avoiding sticky synthetic keys.
        up = await command("hyprctl", "dispatch", key_state("up"))
    return down == "ok" and up == "ok"


def shortcut_keys(hotkey):
    pieces = [piece.strip() for piece in hotkey.split("+")]
    masks = {"SUPER": 64, "ALT": 8, "CTRL": 4, "SHIFT": 1}
    key_names = {"SUPER": "Super", "ALT": "Alt", "CTRL": "Control", "SHIFT": "Shift"}
    modifier_only = all(piece in masks for piece in pieces)
    if modifier_only:
        starts = [
            (
                " + ".join([*(other for other in pieces if other != modifier), key]),
                key,
                sum(masks[other] for other in pieces if other != modifier),
            )
            for modifier in pieces
            for key in (key_names[modifier] + "_L", key_names[modifier] + "_R")
        ]
    else:
        starts = [(hotkey, pieces[-1], sum(masks[modifier] for modifier in pieces[:-1]))]
    return starts, modifier_only


def control_command():
    # Hyprland executes callbacks in the compositor environment, not the daemon's.
    # Native packages keep both Caelum and its vendored dependencies under this root.
    root = Path(__file__).resolve().parent.parent
    return shlex.join(["env", f"PYTHONPATH={root}", sys.executable, "-m", "caelum.cli", "control"])


class Bindings:
    @staticmethod
    async def copy_result(text):
        from .portable import copy_private_result

        await copy_private_result(text)

    def __init__(self, hotkey, recording_mode="hold"):
        self.hotkey = hotkey
        self.recording_mode = recording_mode
        self.installed = False

    async def install(self):
        if (await hypr_json("status")).get("configProvider") != "lua":
            raise RuntimeError("Caelum currently requires Hyprland's Lua configuration API")
        starts, modifier_only = shortcut_keys(self.hotkey)
        binds = await hypr_json("binds")
        if any(
            b["key"].upper() == key.upper() and b["modmask"] == mask
            for _, key, mask in starts
            for b in binds
        ):
            raise RuntimeError(f"Hotkey collision: {self.hotkey}; choose another in config")
        base = control_command()
        # Lua owns the held flag: no autorepeat sessions and release works in either modifier order.
        # Exact binding handles are removed; existing user bindings are never unbound.
        code = f"""
        if _caelum then for _,b in ipairs(_caelum.binds) do b:remove() end end
        _caelum={{binds={{}}, held=false, token=0, prefix={json.dumps(uuid.uuid4().hex)}}}
        local c=_caelum
        local function send(action, suffix)
          hl.dispatch(hl.dsp.exec_cmd({json.dumps(base)} .. " " .. action .. " " .. c.prefix .. c.token .. (suffix or "")))
        end
        c.escape=hl.bind("Escape", function() c.held=false; send("cancel") end,
          {{description="Caelum cancel", ignore_mods=true}})
        c.escape:set_enabled(false)
        table.insert(c.binds,c.escape)
        local function start()
          if c.held then return end
          c.held=true; c.token=c.token+1
          c.escape:set_enabled(true)
          local w=hl.get_active_window()
          send("{'toggle' if self.recording_mode == 'toggle' else 'start'}", " " .. (w and w.address or "none"))
        end
        local function stop()
          if c.held then c.held=false; {'send("stop")' if self.recording_mode == 'hold' else ''} end
        end
        """
        for shortcut, key, _ in starts:
            code += f"""
            table.insert(c.binds,hl.bind({json.dumps(shortcut)}, start,
              {{description="Caelum {'hold to dictate' if self.recording_mode == 'hold' else 'toggle dictation'}", non_consuming={str(modifier_only).lower()}}}))
            table.insert(c.binds,hl.bind({json.dumps(key)}, stop,
              {{release=true,ignore_mods=true,non_consuming=true,transparent=true,
                description="Caelum release"}}))
            """
        out = await command("hyprctl", "eval", code)
        if out != "ok":
            raise RuntimeError("Hyprland rejected Caelum bindings")
        self.installed = True

    async def active(self, enabled):
        await command(
            "hyprctl",
            "eval",
            f"if _caelum then _caelum.escape:set_enabled({str(enabled).lower()}) end",
        )

    async def remove(self):
        if self.installed:
            await command(
                "hyprctl",
                "eval",
                "if _caelum then for _,b in ipairs(_caelum.binds) do b:remove() end; _caelum=nil end",
            )
            self.installed = False


def wayland_env():
    # Layer Shell must interpose libwayland before GTK loads (see upstream linking.md).
    import ctypes.util

    library = ctypes.util.find_library("gtk4-layer-shell")
    if not library:
        raise RuntimeError("Install gtk4-layer-shell")
    env = os.environ.copy()
    env["GDK_BACKEND"] = "wayland"
    env["LD_PRELOAD"] = library + (" " + env["LD_PRELOAD"] if env.get("LD_PRELOAD") else "")
    return env


async def session_locked():
    # Omarchy's lock plugin exposes the requested state before secure lock mapping.
    if not shutil.which("omarchy-shell"):
        from .portable import session_locked as logind_locked

        return await logind_locked()
    value = await command("omarchy-shell", "lock", "isLocked", timeout=2)
    if value not in ("true", "false"):
        raise RuntimeError("Cannot establish Omarchy lock state")
    return value == "true"


async def recovery_notification(core, session, seconds):
    try:
        action = await command(
            "notify-send",
            "--app-name=Caelum",
            "--wait",
            f"--expire-time={int(seconds * 1000)}",
            "--action=retry=Retry",
            "--action=cancel=Cancel",
            "Caelum · dictation paused",
            "Retry or cancel. CLI: caelum control retry / cancel. Audio expires in memory.",
            timeout=seconds + 1,
            interrupt_on_cancel=True,
        )
        if action in ("retry", "cancel") and session == core.session:
            await core.handle(action)
    except (OSError, RuntimeError, TimeoutError):
        if session == core.session and core.pcm is not None:
            await notify(
                "Dictation paused. Run caelum control retry or caelum control cancel before audio expires."
            )
