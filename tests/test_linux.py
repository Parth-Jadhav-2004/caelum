import os
import shlex
import subprocess
import sys
from types import SimpleNamespace
from unittest.mock import AsyncMock

import pytest
from caelum.linux import Bindings, control_command, insert, shortcut_keys


async def test_focus_change_preserves_clipboard_without_paste(monkeypatch):
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr("caelum.linux.command", command)
    monkeypatch.setattr(
        "caelum.linux.hypr_json", AsyncMock(return_value={"address": "0xdef", "pid": 2})
    )
    target = SimpleNamespace(address="0xabc", pid=1, terminal=False, same_paste_field=AsyncMock(return_value=True))
    assert await insert("words", target) is False
    command.assert_not_awaited()


@pytest.mark.parametrize(("terminal", "expected", "mods"), [
    (True, b"Shopping list:  1. Rice 2. Onion 3. Oil", "CTRL SHIFT"),
    (False, b"Shopping list:\n\n1. Rice\n2. Onion\n3. Oil", "CTRL"),
])
async def test_paste_is_addressed_and_terminal_safe(monkeypatch, terminal, expected, mods):
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr("caelum.linux.command", command)
    monkeypatch.setattr(
        "caelum.linux.hypr_json", AsyncMock(return_value={"address": "0xabc", "pid": 1})
    )
    text = "Shopping list:\n\n1. Rice\n2. Onion\n3. Oil"
    assert await insert(text, SimpleNamespace(address="0xabc", pid=1, terminal=terminal, same_paste_field=AsyncMock(return_value=True)))
    assert command.await_args_list[0].args == ("wl-copy", "--type", "text/plain;charset=utf-8")
    assert command.await_args_list[0].kwargs["data"] == expected
    assert command.call_args.args == (
        "hyprctl",
        "dispatch",
        f'hl.dsp.send_key_state({{mods="{mods}",key="V",state="up",window="address:0xabc"}})',
    )


async def test_pid_change_rejects_reused_window_address(monkeypatch):
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr("caelum.linux.command", command)
    monkeypatch.setattr(
        "caelum.linux.hypr_json", AsyncMock(return_value={"address": "0xabc", "pid": 2})
    )
    assert not await insert("words", SimpleNamespace(address="0xabc", pid=1, terminal=False, same_paste_field=AsyncMock(return_value=True)))
    command.assert_not_awaited()


def test_modifier_only_shortcut_covers_both_orders_and_sides():
    starts, modifier_only = shortcut_keys("CTRL + SUPER")
    assert modifier_only
    assert set(starts) == {
        ("SUPER + Control_L", "Control_L", 64),
        ("SUPER + Control_R", "Control_R", 64),
        ("CTRL + Super_L", "Super_L", 4),
        ("CTRL + Super_R", "Super_R", 4),
    }
    assert shortcut_keys("SUPER + ALT + V") == ([("SUPER + ALT + V", "V", 72)], False)


async def test_modifier_only_registration_releases_either_key_without_shadowing(monkeypatch):
    monkeypatch.setattr(
        "caelum.linux.hypr_json", AsyncMock(side_effect=[{"configProvider": "lua"}, []])
    )
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr("caelum.linux.command", command)
    bindings = Bindings("CTRL + SUPER")
    await bindings.install()
    code = command.call_args.args[-1]
    assert code.count('description="Caelum hold to dictate"') == 4
    assert code.count("release=true,ignore_mods=true,non_consuming=true,transparent=true") == 4
    assert 'hl.bind("Control_L", stop' in code
    assert 'hl.bind("Super_R", stop' in code
    assert bindings.installed
    await bindings.remove()


async def test_modifier_shortcut_collision_leaves_other_bindings_untouched(monkeypatch):
    monkeypatch.setattr(
        "caelum.linux.hypr_json",
        AsyncMock(side_effect=[{"configProvider": "lua"}, [{"key": "Super_L", "modmask": 4}]]),
    )
    command = AsyncMock()
    monkeypatch.setattr("caelum.linux.command", command)
    with pytest.raises(RuntimeError, match="collision"):
        await Bindings("CTRL + SUPER").install()
    command.assert_not_awaited()


def test_control_command_restores_package_path_without_daemon_environment(tmp_path):
    # Reproduce the compositor: no PYTHONPATH, and a working directory outside the repo.
    env = os.environ.copy()
    env.pop("PYTHONPATH", None)
    env.pop("VIRTUAL_ENV", None)
    arguments = shlex.split(control_command())
    # Disable site-packages so an editable developer install cannot hide this regression.
    arguments.insert(arguments.index(sys.executable) + 1, "-S")
    result = subprocess.run(
        [*arguments, "--help"],
        cwd=tmp_path, env=env, capture_output=True, text=True, check=True,
    )
    assert "start" in result.stdout and "status" in result.stdout


def test_native_control_command_uses_vendored_library_path(monkeypatch):
    monkeypatch.setattr("caelum.linux.__file__", "/opt/caelum/lib/caelum/linux.py")
    monkeypatch.setattr("caelum.linux.sys.executable", "/usr/bin/python3")
    assert shlex.split(control_command()) == [
        "env", "PYTHONPATH=/opt/caelum/lib", "/usr/bin/python3", "-m", "caelum.cli", "control"
    ]


def test_control_command_quotes_paths_with_spaces(tmp_path, monkeypatch):
    monkeypatch.setattr("caelum.linux.__file__", str(tmp_path / "app library/caelum/linux.py"))
    monkeypatch.setattr("caelum.linux.sys.executable", str(tmp_path / "Python runtime/python"))
    assert shlex.split(control_command())[:3] == [
        "env", f"PYTHONPATH={tmp_path / 'app library'}", str(tmp_path / "Python runtime/python")
    ]


async def test_toggle_shortcut_starts_on_press_and_ignores_release(monkeypatch):
    monkeypatch.setattr(
        "caelum.linux.hypr_json", AsyncMock(side_effect=[{"configProvider": "lua"}, []])
    )
    command = AsyncMock(return_value="ok")
    monkeypatch.setattr("caelum.linux.command", command)
    await Bindings("SUPER + ALT + V", "toggle").install()
    code = command.call_args.args[-1]
    assert 'send("toggle", " " ..' in code
    assert 'send("stop")' not in code
    assert 'if c.held then return end' in code
    assert 'if c.held then c.held=false;  end' in code


async def test_formatted_paste_disabled_with_automatic_copy(monkeypatch):
    from caelum import linux

    clipboard = AsyncMock()
    keyboard = AsyncMock()
    monkeypatch.setattr("caelum.portable.copy_private_result", clipboard)
    monkeypatch.setattr(linux, "command", keyboard)
    target = linux.Target("0xabc", 42, 0, "", terminal=True)
    text = "- First\n- Second"
    assert not await insert(text, target, auto_copy=True, paste_formatted=False)
    clipboard.assert_not_awaited()
    keyboard.assert_not_awaited()


@pytest.mark.parametrize(("text", "allowed"), [
    ("- One\r\n- Two", True), ("One\tTwo", True), ("One line", False),
    ("one\n\x1b[201~two", False), ("one\rtwo\n", False), ("\n\t", False),
])
def test_formatted_paste_text(text, allowed):
    from caelum.keyboard_text import formatted_text

    assert formatted_text(text) is allowed


@pytest.mark.parametrize(("text", "expected"), [
    ("One\r\nTwo\rThree\nFour\tFive", "One Two Three Four Five"),
    (
        "One\vTwo\fThree\x1cFour\x1dFive\x1eSix\x85Seven\u2028Eight\u2029Nine",
        "One Two Three Four Five Six Seven Eight Nine",
    ),
    ("One line", "One line"),
    ("One\x1b[201~Two", None),
])
def test_terminal_paste_text_flattens_separators_and_rejects_controls(text, expected):
    from caelum.keyboard_text import terminal_paste_text

    assert terminal_paste_text(text) == expected


async def test_focus_changes_while_clipboard_is_prepared(monkeypatch):
    from caelum import linux
    from caelum.field_input import FieldProbe

    target = linux.Target("0xabc", 42, 0, "")
    focus = AsyncMock(side_effect=[{"address": target.address, "pid": target.pid}, {"address": "0xdef", "pid": 43}])
    monkeypatch.setattr(linux, "hypr_json", focus)
    monkeypatch.setattr("caelum.field_input.probe_focused_field", AsyncMock(return_value=FieldProbe()))
    command = AsyncMock()
    monkeypatch.setattr(linux, "command", command)

    assert not await insert("1. One\n2. Two", target, paste_formatted=True)
    command.assert_awaited_once()
    assert command.await_args.args[0] == "wl-copy"
