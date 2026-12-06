"""End-to-end keyboard checks on a disposable, interactive Windows runner."""

import asyncio
import ctypes
import os
import subprocess
import sys
import uuid
from pathlib import Path
from types import SimpleNamespace

import pytest

if sys.platform != "win32":
    pytest.skip("Windows desktop adapter", allow_module_level=True)

import win32api
import win32clipboard
import win32con
import win32gui
from caelum.config import App
from caelum.windows_desktop import HUD, Bindings

pytestmark = pytest.mark.skipif(os.getenv("CAELUM_WINDOWS_APP_TESTS") != "1",
                                reason="Requires a disposable interactive Windows desktop")


async def wait_for(check, seconds=20):
    async with asyncio.timeout(seconds):
        while not (result := check()):
            await asyncio.sleep(0.1)
        return result


@pytest.mark.parametrize("app", ["edge", "chrome-rich-editor", "console"])
async def test_real_browser_and_console_input(tmp_path, app, deliver_correction):
    # Never inject into a developer's active session. This job owns its runner desktop.
    session = ctypes.c_ulong()
    assert ctypes.windll.kernel32.ProcessIdToSessionId(os.getpid(), ctypes.byref(session))
    if session.value == 0:
        pytest.skip("Windows runner is on a noninteractive service desktop")
    browser = app != "console"
    browser_exe = (Path(os.environ["ProgramFiles"]) / "Google/Chrome/Application/chrome.exe"
                   if app == "chrome-rich-editor" else
                   Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/Edge/Application/msedge.exe")
    marker = uuid.uuid4().hex
    heard = "update the Redmi · Redmi phone café 42"
    text = "update the README · Redmi phone café 42"
    page = tmp_path / "input.html"
    field = ('<div contenteditable="true" tabindex="0" id="first"></div>' if app == "chrome-rich-editor"
             else '<textarea autofocus id="first"></textarea>')
    page.write_text(f"""<title>Loading</title>
        <style>#first {{ position: fixed; inset: 0; }} textarea#first {{ width: 100%; height: 100%; }}</style>
        {field}<input id="next">
        <script>
          first.onclick = () => {{
            if (document.activeElement === first) document.title = "{marker}-focused";
          }};
          first.oninput = () => {{
            const text = first.value ?? first.innerText;
            document.title = "{marker}" + text.replaceAll("\\n", "|");
            if (text.endsWith("!")) document.getElementById("next").focus();
          }};
          document.getElementById("next").oninput = (event) =>
            document.title = "{marker}-spill " + JSON.stringify([first.value ?? first.innerText, event.target.value]);
          requestAnimationFrame(() => document.title = "{marker}");
        </script>""", encoding="utf-8")
    result = tmp_path / "result"
    child = (
        "import ctypes, msvcrt, pathlib, sys, time; "
        "ctypes.windll.kernel32.SetConsoleTitleW(sys.argv[1]); "
        "assert msvcrt.getwch() == 'q'; "
        "ctypes.windll.kernel32.SetConsoleTitleW(sys.argv[1] + 'q'); "
        "s = ''.join(msvcrt.getwch() for _ in range(int(sys.argv[2]))); "
        "pathlib.Path(sys.argv[3]).write_text(s, encoding='utf-8'); time.sleep(5)"
    )
    binding = Bindings("CTRL+SUPER", "hold")
    args = ([str(browser_exe), "--no-first-run", "--disable-first-run-ui",
             "--user-data-dir=" + str(tmp_path / "profile"), "--app=" + page.as_uri()]
            if browser else [sys.executable, "-c", child, marker, str(len(text)), str(result)])
    process = None
    hud = HUD(App())
    await hud.start()
    binding.core = SimpleNamespace(hud=hud)
    try:
        await binding.install()
        process = subprocess.Popen(args, creationflags=0 if browser else subprocess.CREATE_NEW_CONSOLE)

        def active_window():
            hwnd = win32gui.GetForegroundWindow()
            return hwnd if hwnd and marker in win32gui.GetWindowText(hwnd) else None

        hwnd = await wait_for(active_window)
        if browser:
            # Click the editor as a user would. A new Chrome app window can still
            # own focus in its frame after the page title has appeared.
            def focus_editor():
                if active_window() != hwnd:
                    return False
                if marker + "-focused" in win32gui.GetWindowText(hwnd):
                    return True
                _, _, width, height = win32gui.GetClientRect(hwnd)
                point = win32gui.ClientToScreen(hwnd, (width // 2, height // 2))
                hit = win32gui.WindowFromPoint(point)
                if hit == hwnd or (hit and win32gui.IsChild(hwnd, hit)):
                    win32api.SetCursorPos(point)
                    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN, 0, 0)
                    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP, 0, 0)
                return False

            await wait_for(focus_editor)
        # Wait for the page or console reader to acknowledge actual keyboard
        # input. A new terminal can set its title before its prompt has focus.
        assert active_window() == hwnd
        win32api.keybd_event(ord("Q"), 0, 0, 0)
        win32api.keybd_event(ord("Q"), 0, win32con.KEYEVENTF_KEYUP, 0)
        await wait_for(lambda: marker + "q" in win32gui.GetWindowText(hwnd))

        async def capture():
            target = await binding.target()
            assert target.top == hwnd
            await hud.emit({"state": "starting"})
            await binding.remember_field(target)
            await hud.emit({"state": "processing"})
            return target

        target = await capture()
        delivery = await deliver_correction(heard, target, binding)
        assert delivery == "inserted", (binding.press_generation, binding.focus_generation,
                          await binding.keyboard_lookup if binding.keyboard_lookup else None)
        if browser:
            await wait_for(lambda: marker + "q" + text in win32gui.GetWindowText(hwnd))
            if app == "edge":
                target = await capture()
                bullets = "\n- First\n- Second"
                inserted = await binding.insert(bullets, target, auto_copy=False, paste_formatted=True)
                assert inserted, {
                    "captured_field": await binding.keyboard_lookup if binding.keyboard_lookup else None,
                    "foreground_matches": active_window() == hwnd,
                    "focus_generations": (binding.press_generation, binding.focus_generation),
                    "clipboard_changed": binding.clipboard_sequence != win32clipboard.GetClipboardSequenceNumber(),
                }
                text += "|- First|- Second"
                await wait_for(lambda: marker + "q" + text in win32gui.GetWindowText(hwnd))
            target = await capture()
            try:
                delivered = await binding.insert("!X", target, auto_copy=False)
            except RuntimeError as exc:
                assert "stopped" in str(exc)
            else:
                # SendInput queues keystrokes. Read the disposable page's receipt
                # after Chrome handles them so a spill is distinguishable from a refusal.
                if delivered:
                    await wait_for(lambda: "!" in win32gui.GetWindowText(hwnd)
                                   or marker + "-spill" in win32gui.GetWindowText(hwnd))
                title = win32gui.GetWindowText(hwnd)
                pytest.fail(f"Expected typing to stop after !: {delivered=}, "
                            f"page={title if marker in title else 'unavailable'}, "
                            f"field={await binding.keyboard_lookup if binding.keyboard_lookup else None}, "
                            f"focus={binding.press_generation}/{binding.focus_generation}")
            await wait_for(lambda: marker + "q" + text + "!" in win32gui.GetWindowText(hwnd))
        else:
            await wait_for(lambda: result.exists() and result.read_text(encoding="utf-8") == text)
    finally:
        await binding.remove()
        await hud.close()
        # The browser can have multiple processes. Close only the disposable test window.
        hwnd = win32gui.GetForegroundWindow()
        if hwnd and marker in win32gui.GetWindowText(hwnd):
            win32gui.PostMessage(hwnd, 0x0010, 0, 0)
        if process and process.poll() is None:
            process.terminate()
