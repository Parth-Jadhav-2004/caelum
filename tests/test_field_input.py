import os
from contextlib import asynccontextmanager
from unittest.mock import AsyncMock

import pytest
from caelum import field_input as fi
from dbus_next import Variant


@pytest.mark.parametrize("changed", ["none", "bus", "focus", "window", "readonly", "password", "selection"])
async def test_addresses_original_editable_field_or_preserves_result(monkeypatch, changed):
    field = fi.Field("bus-1", ":1.5", "/field", "/window")
    edits = []

    @asynccontextmanager
    async def connection():
        yield object()

    async def call(_, owner, path, interface, member, signature="", body=None):
        if member == "GetId":
            return ["other" if changed == "bus" else field.bus_id]
        assert owner == field.owner
        if member == "GetRole":
            return [fi.PASSWORD_TEXT if changed == "password" else 61]
        if member == "GetNSelections":
            return [int(changed == "selection")]
        if member == "Get":
            return [Variant("i", 3)]
        if member == "SetCaretOffset":
            assert edits and body == [3 + len(text)]
            return [True]
        if member == "GetState":
            if path == field.window:
                return [[0 if changed == "window" else 1 << fi.ACTIVE, 0]]
            return [[(1 << fi.EDITABLE_STATE) | (0 if changed == "focus" else 1 << fi.FOCUSED),
                     1 << (fi.READ_ONLY - 32) if changed == "readonly" else 0]]
        assert path == field.path and member == "InsertText" and interface == fi.EDITABLE
        edits.append(body)
        return [True]

    monkeypatch.setattr(fi, "connection", connection)
    monkeypatch.setattr(fi, "call", call)
    text = "Café 🛒\n2. Rice"
    assert await fi.insert_field(text, field) is (changed == "none")
    assert edits == ([[3, text, len(text.encode())]] if changed == "none" else [])


async def test_hyprland_changed_target_skips_both_insertion_and_clipboard(monkeypatch):
    from caelum.linux import Target, insert

    target = Target("0xabc", 12, 0, "", field=fi.Field("bus-1", ":1.5", "/field", "/window"))
    monkeypatch.setattr("caelum.linux.hypr_json", AsyncMock(return_value={"address": "0xabc", "pid": 13}))
    direct, typed, clipboard = AsyncMock(), AsyncMock(), AsyncMock()
    monkeypatch.setattr(fi, "insert_field", direct)
    monkeypatch.setattr("caelum.wayland_input.type_text", typed)
    monkeypatch.setattr("caelum.linux.command", clipboard)
    assert not await insert("Only here", target, auto_copy=False)
    direct.assert_not_awaited()
    typed.assert_not_awaited()
    clipboard.assert_not_awaited()


@pytest.mark.parametrize("terminal", [False, True], ids=["editor", "terminal"])
async def test_hyprland_pastes_complete_corrected_sentence_without_atspi(
    monkeypatch, terminal, deliver_correction,
):
    from types import SimpleNamespace

    from caelum.linux import Target

    target = Target("0xabc", 12, 0, "", terminal=terminal, field=None)
    monkeypatch.setattr("caelum.linux.hypr_json", AsyncMock(return_value={"address": "0xabc", "pid": 12}))
    monkeypatch.setattr(fi, "probe_focused_field", AsyncMock(return_value=fi.FieldProbe()))
    typed = AsyncMock(return_value=True)
    clipboard = AsyncMock(return_value="ok")
    monkeypatch.setattr("caelum.wayland_input.type_text", typed)
    monkeypatch.setattr("caelum.linux.command", clipboard)

    outcome = await deliver_correction("update the Redmi in VS Code", target, SimpleNamespace())
    assert outcome == "inserted"
    typed.assert_not_awaited()
    copied, down, up = clipboard.await_args_list
    assert copied.args[0] == "wl-copy"
    assert copied.kwargs["data"] == b"update the README in VS Code"
    assert 'key="V",state="down"' in down.args[-1]
    assert 'key="V",state="up"' in up.args[-1]



@pytest.mark.parametrize("separator", ["\n", "\r", "\r\n", "\u2028", "\u2029"])
async def test_multiline_without_a_known_field_never_opens_the_keyboard(monkeypatch, separator):
    from caelum import linux, wayland_input

    target = linux.Target("0xabc", 42, 0, "")
    monkeypatch.setattr(linux, "same_window", AsyncMock(return_value=True))
    monkeypatch.setattr(fi, "probe_focused_field", AsyncMock(return_value=fi.FieldProbe()))
    monkeypatch.setattr(wayland_input, "wayland_socket_path", lambda: pytest.fail("opened keyboard"))

    assert not await linux.insert(f"first{separator}second", target, auto_copy=False)


@pytest.mark.parametrize("current", [
    fi.FieldProbe(blocked=True),
    fi.FieldProbe(field=fi.Field("bus-1", ":1.9", "/new-field", "/window")),
    fi.FieldProbe(terminal=True),
], ids=["password", "different-editable-field", "terminal"])
async def test_keyboard_fallback_rechecks_widget_after_recording(monkeypatch, current):
    from caelum import linux, wayland_input

    target = linux.Target("0xabc", 42, 0, "")
    probe = AsyncMock(side_effect=[fi.FieldProbe(), current])
    monkeypatch.setattr(fi, "probe_focused_field", probe)
    monkeypatch.setattr(linux, "hypr_json", AsyncMock(return_value={"address": target.address, "pid": target.pid}))
    monkeypatch.setattr(wayland_input, "wayland_socket_path", lambda: pytest.fail("opened keyboard"))

    await target.remember_field()
    assert not await linux.insert("first line\nsecond line", target, auto_copy=False)
    assert [call.args for call in probe.await_args_list] == [(42,), (42,)]


async def test_hyprland_respects_atspi_refusal_password_and_self_window(monkeypatch):
    from caelum.linux import Target, insert

    monkeypatch.setattr("caelum.linux.hypr_json", AsyncMock(return_value={"address": "0xabc", "pid": 12}))
    typed = AsyncMock(return_value=True)
    monkeypatch.setattr("caelum.wayland_input.type_text", typed)

    # Known AT-SPI field refused (e.g. active selection or widget focus moved): do not bypass.
    monkeypatch.setattr(fi, "insert_field", AsyncMock(return_value=False))
    atspi_target = Target("0xabc", 12, 0, "", field=fi.Field("bus-1", ":1.5", "/field", "/window"))
    assert await insert("Skip fallback", atspi_target, auto_copy=False) is False

    # Detected AT-SPI password field: never type into it.
    password_target = Target("0xabc", 12, 0, "", blocked_field=True)
    assert await insert("secret", password_target, auto_copy=False) is False

    # Caelum's own Home window without an editable field: keep Copy transcript on Home.
    self_target = Target("0xabc", 12, 0, "", self_window=True)
    assert await insert("From Home", self_target, auto_copy=False) is False
    typed.assert_not_awaited()


@pytest.mark.parametrize("role, editable", [(fi.PASSWORD_TEXT, True), (61, False)])
async def test_probe_blocks_password_and_noneditable_widgets(monkeypatch, role, editable):
    @asynccontextmanager
    async def connection():
        yield object()

    async def call(_, owner, path, interface, member, signature="", body=None):
        if member == "GetId":
            return ["bus-1"]
        if member == "GetChildren":
            return [[(":1.9", "/org/a11y/atspi/accessible/root")]]
        if member == "GetConnectionUnixProcessID":
            return [42]
        if member == "GetItems":
            return [[
                [(":1.9", "/win"), (":1.9", "/app"), (":1.9", "/app"), 0, 0, [fi.ACCESSIBLE], "", 23, "", [1 << fi.ACTIVE, 0]],
                [(":1.9", "/pw"), (":1.9", "/app"), (":1.9", "/win"), 0, 0, [fi.ACCESSIBLE, fi.EDITABLE], "", role, "", [(1 << fi.FOCUSED) | (int(editable) << fi.EDITABLE_STATE), 0]],
            ]]
        raise AssertionError(f"unexpected call: {member}")

    monkeypatch.setattr(fi, "connection", connection)
    monkeypatch.setattr(fi, "call", call)
    assert await fi.probe_focused_field(42) == fi.FieldProbe(blocked=True)
    assert await fi.focused_field(42) is None


@pytest.mark.parametrize("use_cache", [True, False], ids=["cache", "collection"])
@pytest.mark.parametrize("focused_child", [False, True], ids=["terminal", "terminal-child"])
async def test_untagged_terminal_rejects_multiline_before_opening_keyboard(monkeypatch, use_cache, focused_child):
    from caelum import linux, wayland_input

    owner = ":1.9"
    roles = {"/window": 23, "/terminal": fi.TERMINAL}
    parents = {"/window": "/app", "/terminal": "/window", "/child": "/terminal"}
    focused = "/child" if focused_child else "/terminal"
    if focused_child:
        roles["/child"] = 61

    def flags(path):
        if path == "/window":
            return [1 << fi.ACTIVE, 0]
        return [1 << fi.FOCUSED if path == focused else 0, 0]

    @asynccontextmanager
    async def connection():
        yield object()

    async def call(_, destination, path, interface, member, signature="", body=None):
        if member == "GetId":
            return ["bus-1"]
        if member == "GetChildren":
            return [[(owner, "/app")]]
        if member == "GetConnectionUnixProcessID":
            return [42]
        if member == "GetItems":
            if not use_cache:
                raise RuntimeError("Cache unavailable")
            return [[[(owner, node), (owner, "/app"), (owner, parents[node]), 0, 0,
                      [fi.ACCESSIBLE], "", role, "", flags(node)] for node, role in roles.items()]]
        if member == "GetMatches":
            assert body[0][0] == [1 << fi.FOCUSED, 0] and body[0][6] == []
            return [[(owner, focused)]]
        if member == "GetRole":
            return [roles[path]]
        if member == "GetState":
            return [flags(path)]
        if member == "Get" and body == [fi.ACCESSIBLE, "Parent"]:
            return [Variant("(so)", [owner, parents[path]])]
        raise AssertionError(f"unexpected call: {member}")

    monkeypatch.setattr(fi, "connection", connection)
    monkeypatch.setattr(fi, "call", call)
    monkeypatch.setattr(linux, "hypr_json", AsyncMock(return_value={"address": "0xabc", "pid": 42}))
    monkeypatch.setattr(wayland_input, "wayland_socket_path", lambda: pytest.fail("opened keyboard"))
    target = linux.Target("0xabc", 42, 0, "")
    await target.remember_field()
    assert target.terminal and target.field is None and not target.blocked_field
    assert not await linux.insert("first line\nsecond line", target, auto_copy=False)


@pytest.mark.parametrize("class_key", ["class", "initialClass"])
async def test_wayland_dashboard_preserves_transcript_for_copy(monkeypatch, class_key):
    from caelum import linux, wayland_input
    from caelum.launcher import APP_ID

    dashboard = {"address": "0xabc", "pid": os.getpid() + 1, class_key: APP_ID}
    replies = {"clients": [dashboard], "monitors": [], "activewindow": dashboard}
    monkeypatch.setattr(linux, "hypr_json", AsyncMock(side_effect=replies.__getitem__))
    monkeypatch.setattr(fi, "probe_focused_field", AsyncMock(return_value=fi.FieldProbe()))
    monkeypatch.setattr(wayland_input, "wayland_socket_path", lambda: pytest.fail("opened keyboard"))

    target = await linux.target_at_press()
    await target.remember_field()
    assert not await linux.insert("Keep this transcript", target, auto_copy=False)


@pytest.mark.parametrize("failure", ["none", "field-changed", "password", "window-changed", "no-permission"])
async def test_hyprland_list_uses_one_paste_into_the_original_field(monkeypatch, failure):
    from caelum import linux

    field = fi.Field("bus", ":1.4", "/input", "/window")
    target = linux.Target("0xabc", 42, 0, "", paste_field=field)
    probe = fi.FieldProbe(paste_field=field)
    current = {"address": target.address, "pid": target.pid}
    if failure == "field-changed":
        probe = fi.FieldProbe(paste_field=fi.Field("bus", ":1.4", "/other", "/window"))
    elif failure == "password":
        probe = fi.FieldProbe(blocked=True)
    elif failure == "window-changed":
        current["pid"] += 1
    monkeypatch.setattr(fi, "probe_focused_field", AsyncMock(return_value=probe))
    monkeypatch.setattr(linux, "hypr_json", AsyncMock(return_value=current))
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr(linux, "command", command)
    words = "- First\n- Second"
    assert await linux.insert(words, target, auto_copy=False, paste_formatted=failure != "no-permission") is (
        failure == "none"
    )
    if failure == "none":
        assert command.await_args_list[0].kwargs["data"] == words.encode()
        assert command.await_count == 3
        assert all('mods="CTRL",key="V"' in call.args[-1] for call in command.await_args_list[1:])
    else:
        command.assert_not_awaited()


async def test_numbered_points_reach_original_hyprland_window_without_atspi(monkeypatch, deliver_correction):
    from types import SimpleNamespace

    from caelum import linux

    target = linux.Target("0xabc", 42, 0, "")
    monkeypatch.setattr(fi, "probe_focused_field", AsyncMock(return_value=fi.FieldProbe()))
    monkeypatch.setattr(linux, "hypr_json", AsyncMock(return_value={"address": target.address, "pid": target.pid}))
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr(linux, "command", command)
    await target.remember_field()

    result = await deliver_correction(
        "First point is going on a motorcycle ride Second is cleaning the bike Third is riding home.",
        target, SimpleNamespace(), engine="local",
    )

    assert result == "inserted"
    copy, down, up = command.await_args_list
    assert copy.kwargs["data"].decode().splitlines() == [
        "1. Going on a motorcycle ride", "2. Cleaning the bike", "3. Riding home",
    ]
    assert all("address:0xabc" in call.args[-1] for call in (down, up))


@pytest.mark.parametrize("destination", ["same-pane", "different-pane", "read-only", "button", "password"])
async def test_local_dictation_rechecks_ghostty_render_surface(monkeypatch, deliver_correction, destination):
    from types import SimpleNamespace

    from caelum import linux

    owner = ":1.8"
    pane = "/com/mitchellh/ghostty/a11y/pane1"
    focused = pane
    role = 39  # Ghostty exposes its render surface as a panel.
    read_only = 0
    parent_role = 39

    @asynccontextmanager
    async def connection():
        yield object()

    async def call(bus, name, path, interface, member, signature="", body=None):
        if member == "GetId":
            return ["bus-1"]
        if member == "GetChildren":
            return [[(owner, fi.ROOT)]]
        if member == "GetConnectionUnixProcessID":
            return [42]
        if member == "GetItems":
            def row(path, parent, role, flags, upper_flags=0):
                return [(owner, path), (owner, fi.ROOT), (owner, parent), 0, 0,
                        [fi.ACCESSIBLE], "", role, "", [flags, upper_flags]]
            return [[row("/win", fi.ROOT, 69, 1 << fi.ACTIVE),
                     row("/parent", "/win", parent_role, 0),
                     row(focused, "/parent", role, (1 << fi.FOCUSED) | (1 << fi.FOCUSABLE), read_only)]]
        raise AssertionError(member)

    monkeypatch.setattr(fi, "connection", connection)
    monkeypatch.setattr(fi, "call", call)
    target = linux.Target("0xabc", 42, 0, "", terminal=True)
    await target.remember_field()
    if destination == "different-pane":
        focused = "/com/mitchellh/ghostty/a11y/pane2"
    elif destination == "button":
        role = 43
    elif destination == "read-only":
        read_only = 1 << (fi.READ_ONLY - 32)
    elif destination == "password":
        parent_role = fi.PASSWORD_TEXT
    monkeypatch.setattr(linux, "same_window", AsyncMock(return_value=True))
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr(linux, "command", command)
    outcome = await deliver_correction("local test", target, SimpleNamespace(), engine="local")
    if destination == "same-pane":
        assert outcome == "inserted"
        assert command.await_args_list[0].args[0] == "wl-copy"
        assert '"CTRL SHIFT"' in command.await_args_list[1].args[2]
    else:
        assert outcome == "ready_to_copy"
        command.assert_not_awaited()


async def test_terminal_with_editable_interface_remembers_its_paste_destination(monkeypatch):
    from caelum import linux

    original = fi.Field("bus", ":1.8", "/pane1", "/window")
    other = fi.Field("bus", ":1.8", "/pane2", "/window")
    probe = AsyncMock(side_effect=[fi.FieldProbe(field=field) for field in (original, original, other)])
    monkeypatch.setattr(fi, "probe_focused_field", probe)
    target = linux.Target("0xabc", 42, 0, "", terminal=True)
    await target.remember_field()
    assert target.field is None and target.paste_field == original
    assert await target.same_paste_field()
    assert not await target.same_paste_field()
