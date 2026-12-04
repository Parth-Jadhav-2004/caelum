"""Portable session, portal protocol, and delivery behavior without cloud access."""

import asyncio
from types import SimpleNamespace
from unittest.mock import AsyncMock, Mock

import pytest
from caelum.config import Config
from caelum.orchestrator import Orchestrator
from caelum.portable import (
    HUD,
    PATH,
    SHORTCUTS,
    Bindings,
    backend_name,
    portal_trigger,
    session_locked,
)
from caelum.service import model_download_feedback
from dbus_next import Message, MessageType, Variant


def test_backend_selection(monkeypatch):
    config = Config()
    monkeypatch.delenv("HYPRLAND_INSTANCE_SIGNATURE", raising=False)
    assert backend_name(config) == "portable"
    monkeypatch.setenv("HYPRLAND_INSTANCE_SIGNATURE", "test")
    assert backend_name(config) == "hyprland"
    config.app.backend = "portable"
    assert backend_name(config) == "portable"


def test_portal_trigger():
    assert portal_trigger("SUPER + ALT + V") == "LOGO+ALT+V"
    assert portal_trigger("CTRL + SHIFT + D") == "CTRL+SHIFT+D"
    assert portal_trigger("CTRL + SUPER") is None


async def test_portable_lock_state_fails_closed(monkeypatch):
    command = AsyncMock(side_effect=["no", "yes", "unknown"])
    monkeypatch.setattr("caelum.portable.command", command)
    assert not await session_locked()
    assert await session_locked()
    with pytest.raises(RuntimeError, match="lock state"):
        await session_locked()


async def test_absent_portal_keeps_manual_controls(monkeypatch):
    monkeypatch.setattr(
        "caelum.portable.MessageBus",
        lambda: SimpleNamespace(connect=AsyncMock(side_effect=OSError("No session bus"))),
    )
    bindings = Bindings("SUPER + ALT + V")
    await bindings.install()
    assert bindings.mode == "manual"
    assert bindings.bus is None
    assert "Shortcut inactive" in bindings.description and "Record / Finish" in bindings.description


@pytest.mark.parametrize("approved", [True, False])
async def test_portal_binds_factory_trigger_or_reports_fallback(monkeypatch, approved):
    monkeypatch.delenv("HYPRLAND_INSTANCE_SIGNATURE", raising=False)
    bindings = Bindings(Config().app.hotkey)
    bus = Mock()
    monkeypatch.setattr("caelum.portable.MessageBus", lambda: SimpleNamespace(connect=AsyncMock(return_value=bus)))
    bindings.call = AsyncMock(return_value=[":1.7"])
    shortcuts = [["dictate", {"trigger_description": Variant("s", "Custom binding")}]] if approved else []
    bindings.request = AsyncMock(side_effect=[
        {"session_handle": Variant("s", "/session/test")},
        {"shortcuts": Variant("a(sa{sv})", shortcuts)},
    ])
    await bindings.install()
    method, _, arguments, _ = bindings.request.await_args.args
    assert method == "BindShortcuts"
    assert arguments[1][0][1]["preferred_trigger"].value == "LOGO+ALT+V"
    assert bindings.installed == approved
    if approved:
        assert bindings.mode == "portal" and bindings.description == "Custom binding"
    else:
        assert bindings.mode == "manual" and "Record / Finish recording" in bindings.description
        bus.disconnect.assert_called_once()


async def test_modifier_only_never_requests_portal():
    bindings = Bindings("CTRL + SUPER")
    await bindings.install()
    assert bindings.bus is None
    assert bindings.mode == "manual"


@pytest.mark.parametrize(("shortcuts", "mode", "description"), [
    ([["dictate", {"trigger_description": Variant("s", "Alt+D")}]], "portal", "Alt+D"),
    ([["dictate", {}]], "portal", "keys not reported"),
    ([], "manual", "Use Record"),
])
async def test_new_session_reports_desktop_binding_not_preference(monkeypatch, shortcuts, mode, description):
    bus = Mock()
    monkeypatch.setattr("caelum.portable.MessageBus", lambda: SimpleNamespace(connect=AsyncMock(return_value=bus)))
    bindings = Bindings("CTRL + ALT + D")
    bindings.call = AsyncMock(return_value=[":1.7"])
    bindings.request = AsyncMock(side_effect=[
        {"session_handle": Variant("s", "/session/new")},
        {"shortcuts": Variant("a(sa{sv})", shortcuts)},
    ])
    await bindings.install()
    member, _, (session, requested, _), _ = bindings.request.await_args.args
    assert member == "BindShortcuts" and session == "/session/new"
    assert requested[0][1]["preferred_trigger"].value == "CTRL+ALT+D"
    assert bindings.mode == mode and description in bindings.description


async def test_portal_request_accepts_response_before_method_reply():
    bindings = Bindings("SUPER + ALT + V")
    bindings.bus = SimpleNamespace(unique_name=":1.42")
    bindings.owner = ":1.7"

    async def call(interface, member, signature, body):
        token = body[-1]["handle_token"].value
        path = f"/org/freedesktop/portal/desktop/request/1_42/{token}"
        bindings.signal(
            Message(
                path=path,
                interface="org.freedesktop.portal.Request",
                member="Response",
                message_type=MessageType.SIGNAL,
                sender=":1.7",
                signature="ua{sv}",
                body=[0, {"session_handle": Variant("s", "/session/test")}],
            )
        )
        return [path]

    bindings.call = call
    result = await bindings.request("CreateSession", "a{sv}", [], {})
    assert result["session_handle"].value == "/session/test"
    assert not bindings.pending and not bindings.request_paths


async def test_portal_rejects_spoofed_and_unrelated_signals():
    bindings = Bindings("SUPER + ALT + V")
    bindings.owner = ":1.7"
    bindings.session = "/session/test"
    for sender, session in ((":1.8", "/session/test"), (":1.7", "/session/other")):
        bindings.signal(
            Message(
                path=PATH,
                interface=SHORTCUTS,
                member="Activated",
                sender=sender,
                message_type=MessageType.SIGNAL,
                signature="osta{sv}",
                body=[session, "dictate", 1, {}],
            )
        )
    assert bindings.events.empty()
    bindings.signal(
        Message(
            path=PATH,
            interface=SHORTCUTS,
            member="Activated",
            sender=":1.7",
            message_type=MessageType.SIGNAL,
            signature="osta{sv}",
            body=["/session/test", "dictate", 1, {}],
        )
    )
    assert bindings.events.get_nowait() == "Activated"


async def test_portal_press_repeat_and_release_have_one_session():
    bindings = Bindings("SUPER + ALT + V")
    bindings.mode = "portal"
    disconnected = asyncio.Future()

    async def wait_for_disconnect():
        await disconnected

    bindings.bus = SimpleNamespace(wait_for_disconnect=wait_for_disconnect)
    bindings.core = SimpleNamespace(handle=AsyncMock())
    monitor = asyncio.create_task(bindings.monitor())
    try:
        for event in ("Activated", "Activated", "Deactivated"):
            bindings.events.put_nowait(event)
        for _ in range(10):
            await asyncio.sleep(0)
        assert not monitor.done()
        calls = bindings.core.handle.call_args_list
        assert [call.args[0] for call in calls] == ["start", "stop"]
        assert calls[0].args[1] == calls[1].args[1]
    finally:
        monitor.cancel()
        await asyncio.gather(monitor, return_exceptions=True)


async def test_notifications_deduplicate_recording_frames(monkeypatch):
    command = AsyncMock(return_value="42")
    monkeypatch.setattr("caelum.portable.command", command)
    hud = HUD(Config().app)
    for state in ("starting", "listening", "recording", "recording", "processing", "saved"):
        await hud.emit({"state": state})
    assert command.await_count == 3
    assert "--replace-id=42" in command.call_args.args
    assert "Copy text" in command.call_args.args[-1]


@pytest.mark.parametrize(("progress", "end", "notice"), [
    ("downloading", "ready", "Downloading speech model"),
    ("stalled", "paused", "Model download stalled"),
    ("verifying", "cancelled", "Loading speech model"),
])
async def test_ending_model_download_feedback_is_silent(monkeypatch, progress, end, notice):
    command = AsyncMock(return_value="42")
    monkeypatch.setattr("caelum.portable.command", command)
    config = Config()
    core = Orchestrator(config, None, HUD(config.app), None)

    await model_download_feedback(core, progress)
    await model_download_feedback(core, end)
    assert core.state == "hidden"
    assert [call.args[-1] for call in command.await_args_list] == [notice]

    await model_download_feedback(core, progress)
    assert [call.args[-1] for call in command.await_args_list] == [notice, notice]


@pytest.mark.parametrize("state", ["listening", "processing"])
async def test_cancelling_dictation_still_notifies(monkeypatch, state):
    command = AsyncMock(return_value="42")
    monkeypatch.setattr("caelum.portable.command", command)
    hud = HUD(Config().app)
    await hud.emit({"state": state})
    await hud.emit({"state": "hidden"})
    assert command.await_args.args[-1] == "Recording cancelled."
    assert "--replace-id=42" in command.await_args.args


async def test_portable_service_controls_without_hyprland_or_audio(tmp_path, monkeypatch):
    import json
    from dataclasses import asdict

    from caelum.service import serve

    monkeypatch.setattr(
        "caelum.orchestrator.RecordingMedia",
        lambda: SimpleNamespace(pause=AsyncMock(), resume=AsyncMock()),
    )
    config = Config()
    config.app.backend = "portable"
    config.app.hotkey = "CTRL + ALT + V"
    # Cleanup verification must never gate recording, even with an invalid model/key.
    config.cleanup.model = "unavailable-model"
    config.cleanup.key_env = "CAELUM_MISSING_CLEANUP_KEY"
    monkeypatch.delenv(config.cleanup.key_env, raising=False)
    monkeypatch.setattr(
        "caelum.providers.Providers.models", AsyncMock(side_effect=AssertionError("startup probe"))
    )
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(tmp_path))
    monkeypatch.setenv(config.stt.key_env, "unused-test-credential")
    bus = Mock(unique_name=":1.42")
    monkeypatch.setattr("caelum.portable.MessageBus", lambda: SimpleNamespace(connect=AsyncMock(return_value=bus)))
    prompt = asyncio.Event()
    closed = []

    async def call(self, interface, member, signature="", body=None, path=PATH, **kwargs):
        if member == "GetNameOwner":
            return [":1.7"]
        if member in ("CreateSession", "BindShortcuts"):
            request = f"{PATH}/request/1_42/{body[-1]['handle_token'].value}"
            if member == "CreateSession":
                self.pending[request].set_result([0, {"session_handle": Variant("s", "/session/test")}])
            else:
                prompt.set()  # No response: the desktop approval dialog remains open.
            return [request]
        if member == "Close":
            closed.append((interface, path))
        return []

    monkeypatch.setattr(Bindings, "call", call)
    monkeypatch.setattr("caelum.portable.session_locked", AsyncMock(return_value=False))
    monkeypatch.setattr("caelum.portable.HUD.emit", AsyncMock())

    async def monitor(*args):
        await asyncio.Future()

    monkeypatch.setattr("caelum.service.safety_monitor", monitor)

    class Capture:
        size = 0
        level = 0
        error = False
        full = False
        speaking = False
        history = [0] * 17
        speech_ms = 0

        def __init__(self, config):
            pass

        def start(self):
            pass

        def stop(self):
            pass

        def discard(self):
            pass

    monkeypatch.setattr("caelum.orchestrator.Capture", Capture)
    service = asyncio.create_task(serve(config, tmp_path / "config.toml"))
    path = tmp_path / "caelum/control.sock"

    async def control(action, **arguments):
        reader, writer = await asyncio.open_unix_connection(str(path))
        writer.write(json.dumps({"action": action, **arguments}).encode() + b"\n")
        await writer.drain()
        reply = json.loads(await reader.readline())
        writer.close()
        await writer.wait_closed()
        assert "error" not in reply
        return reply

    try:
        async with asyncio.timeout(5):
            while not path.exists():
                if service.done():
                    service.result()
                await asyncio.sleep(0.01)
        await asyncio.wait_for(prompt.wait(), 2)
        status = await control("status")
        assert (status["backend"], status["shortcut_mode"]) == ("portable", "pending")
        assert "Waiting" in status["shortcut_description"]
        settings = asdict(config)
        settings["app"]["hotkey"] = "CTRL + ALT + D"
        await control("settings", config=settings)
        assert (await control("status"))["hotkey"] == "CTRL + ALT + V"
        await control("pause")
        assert (await control("status"))["paused"]
        await control("toggle")
        assert (await control("status"))["state"] == "hidden"
        await control("resume")
        assert not (await control("status"))["paused"]
        for _ in range(2):
            await control("toggle")
            assert (await control("status"))["state"] == "listening"
            await control("toggle")
            assert (await control("status"))["state"] == "hidden"
        await control("prepare-update")  # Non-discarding stop/restart.
        await asyncio.wait_for(service, 5)
        assert [interface for interface, _ in closed] == [
            "org.freedesktop.portal.Request", "org.freedesktop.portal.Session",
        ]
        bus.disconnect.assert_called_once()
        assert not path.exists()
    finally:
        if not service.done():
            service.cancel()
        await asyncio.gather(service, return_exceptions=True)


@pytest.mark.parametrize("wayland", [True, False])
async def test_history_off_clipboard_uses_stdin(monkeypatch, wayland):
    from caelum.portable import copy_private_result

    monkeypatch.setenv("DISPLAY", ":1")
    if wayland:
        monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-1")
    else:
        monkeypatch.delenv("WAYLAND_DISPLAY", raising=False)
    command = AsyncMock()
    monkeypatch.setattr("caelum.portable.command", command)
    await copy_private_result("Private text")
    args, kwargs = command.call_args
    assert args[0] == ("wl-copy" if wayland else "xclip")
    assert "Private text" not in str(args)
    assert kwargs["data"] == b"Private text"
    assert kwargs["capture_output"] is False


@pytest.mark.parametrize(("terminal", "expected", "chord"), [
    (True, "- One - Two", "ctrl+shift+v"),
    (False, "- One\n- Two", "ctrl+v"),
])
@pytest.mark.parametrize("focus", [["99", "99"], ["99", "100"], ["100"]])
async def test_x11_paste_rechecks_original_target(monkeypatch, focus, terminal, expected, chord):
    from caelum import portable

    monkeypatch.delenv("WAYLAND_DISPLAY", raising=False)
    original = SimpleNamespace(
        address="99", terminal=terminal, same_paste_field=AsyncMock(return_value=True)
    )
    calls = AsyncMock(side_effect=[*focus, "ok"])
    copy = AsyncMock()
    monkeypatch.setattr(portable, "command", calls)
    monkeypatch.setattr(portable, "copy_private_result", copy)
    text = "- One\n- Two"
    assert await Bindings("Ctrl+Alt+V").paste_formatted(text, original) is (focus == ["99", "99"])
    if focus[0] == "99":
        copy.assert_awaited_once_with(expected)
    else:
        copy.assert_not_awaited()
    if focus[-1] == "99":
        calls.assert_awaited_with("xdotool", "key", "--window", "99", chord)
    else:
        assert all("key" not in call.args for call in calls.await_args_list)


@pytest.mark.parametrize(("prop", "terminal", "self_window"), [
    ('WM_CLASS = "com.mitchellh.ghostty"', True, False),
    ('WM_CLASS = "io.caelum.Dictation"', False, True),
    ('WM_CLASS = "Chromium"', False, False),
    ("WM_CLASS:  not found.", False, False),
])
async def test_x11_identifies_window_class_with_bookworm_tools(monkeypatch, prop, terminal, self_window):
    monkeypatch.setenv("DISPLAY", ":1")
    monkeypatch.delenv("WAYLAND_DISPLAY", raising=False)
    commands = {
        ("xdotool", "getwindowfocus"): "99",
        ("xdotool", "getwindowpid", "99"): "123",
        ("xprop", "-id", "99", "-notype", "-f", "WM_CLASS", "8s", r" = $1\n", "WM_CLASS"): prop,
    }
    monkeypatch.setattr("caelum.portable.command", AsyncMock(side_effect=lambda *args: commands[args]))
    target = await Bindings("Ctrl+Alt+V").target()
    assert (target.address, target.pid, target.terminal, target.self_window) == ("99", 123, terminal, self_window)
