"""End-to-end keyboard checks on a disposable, interactive Windows runner."""

import asyncio
import ctypes
import os
import subprocess
import sys
import uuid
from pathlib import Path

import pytest

if sys.platform != "win32":
    pytest.skip("Windows desktop adapter", allow_module_level=True)

import win32gui
from caelum.windows_desktop import Bindings

pytestmark = pytest.mark.skipif(os.getenv("CAELUM_WINDOWS_APP_TESTS") != "1",
                                reason="Requires a disposable interactive Windows desktop")


async def wait_for(check, seconds=20):
    async with asyncio.timeout(seconds):
        while not (result := check()):
            await asyncio.sleep(0.1)
        return result


@pytest.mark.parametrize("browser", [True, False], ids=["edge", "console"])
async def test_real_browser_and_console_input(tmp_path, browser):
    # Never inject into a developer's active session. This job owns its runner desktop.
    session = ctypes.c_ulong()
    assert ctypes.windll.kernel32.ProcessIdToSessionId(os.getpid(), ctypes.byref(session))
    if session.value == 0:
        pytest.skip("Windows runner is on a noninteractive service desktop")
    edge = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/Edge/Application/msedge.exe"
    marker = uuid.uuid4().hex
    text = "Caelum café 42"
    page = tmp_path / "input.html"
    page.write_text(f"""<title>{marker}</title><textarea autofocus id="first"></textarea><input id="next">
        <script>
          first.oninput = () => {{
            document.title = "{marker}" + first.value;
            if (first.value.endsWith("!")) document.getElementById("next").focus();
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
    args = ([str(edge), "--no-first-run", "--disable-first-run-ui",
             "--user-data-dir=" + str(tmp_path / "profile"), "--app=" + page.as_uri()]
            if browser else [sys.executable, "-c", child, marker, str(len(text)), str(result)])
    process = subprocess.Popen(args, creationflags=0 if browser else subprocess.CREATE_NEW_CONSOLE)
    try:
        def active_window():
            hwnd = win32gui.GetForegroundWindow()
            return hwnd if hwnd and marker in win32gui.GetWindowText(hwnd) else None

        hwnd = await wait_for(active_window)
        async def capture():
            async with asyncio.timeout(12):
                while active_window() == hwnd:
                    target = await binding.target()
                    await binding.remember_field(target)
                    if target.top == hwnd and binding.keyboard_field:
                        return target
                    await asyncio.sleep(0.15)
                pytest.fail("Test window lost focus")
        target = await capture()
        assert await binding.insert(text, target, auto_copy=False)
        if browser:
            await wait_for(lambda: marker + text in win32gui.GetWindowText(hwnd))
            target = await capture()
            with pytest.raises(RuntimeError, match="stopped"):
                await binding.insert("!X", target, auto_copy=False)
            await wait_for(lambda: marker + text + "!" in win32gui.GetWindowText(hwnd))
        else:
            await wait_for(lambda: result.exists() and result.read_text(encoding="utf-8") == text)
    finally:
        # Edge can have multiple processes. Close only the disposable test window.
        hwnd = win32gui.GetForegroundWindow()
        if hwnd and marker in win32gui.GetWindowText(hwnd):
            win32gui.PostMessage(hwnd, 0x0010, 0, 0)
        if process.poll() is None:
            process.terminate()
