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
async def test_real_browser_and_console_input(tmp_path, app):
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
    text = "Caelum café 42"
    page = tmp_path / "input.html"
    field = ('<div contenteditable="true" tabindex="0" id="first"></div>' if app == "chrome-rich-editor"
             else '<textarea autofocus id="first"></textarea>')
    page.write_text(f"""<title>{marker}</title>{field}<input id="next">
        <script>
          first.focus();
          first.oninput = () => {{
            const text = first.value ?? first.textContent;
            document.title = "{marker}" + text;
            if (text.endsWith("!")) document.getElementById("next").focus();
          }};
          document.getElementById("next").oninput = () => document.title = "{marker}-spill";
        </script>""", encoding="utf-8")
    result = tmp_path / "result"
    child = (
        "import ctypes, msvcrt, pathlib, sys, time; "
        "ctypes.windll.kernel32.SetConsoleTitleW(sys.argv[1]); "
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
            # A window title appears before the browser necessarily gives the
            # page keyboard focus. Verify that a normal key reaches the field.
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
        inserted = await binding.insert(text, target, auto_copy=False)
        assert inserted, (binding.press_generation, binding.focus_generation,
                          await binding.keyboard_lookup if binding.keyboard_lookup else None)
        if browser:
            await wait_for(lambda: marker + "q" + text in win32gui.GetWindowText(hwnd))
            target = await capture()
            with pytest.raises(RuntimeError, match="stopped"):
                await binding.insert("!X", target, auto_copy=False)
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
