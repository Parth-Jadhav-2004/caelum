import asyncio
import os
import subprocess
import tempfile
import traceback
import uuid
from pathlib import Path

import win32con
import win32gui
from comtypes.client import CreateObject
from caelum import windows_input
from caelum.config import App
from caelum.windows_desktop import Bindings, HUD, focused_target

root = Path(os.environ["RUNNER_TEMP"])
uia = windows_input.automation_types()
automation = CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
edge = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/Edge/Application/msedge.exe"
wt = next((root / "terminal").rglob("WindowsTerminal.exe"))
opencode = next((root / "opencode").rglob("opencode.exe"))


async def test_app(kind, folder):
    marker = "CaelumTest" + uuid.uuid4().hex
    phrase = "dictated sample"
    page = folder / "index.html"
    field = '<textarea autofocus id="field"></textarea>' if kind == "textarea" else '<div contenteditable="true" tabindex="0" id="field"></div>'
    page.write_text(f'<title>{marker}</title>{field}<script>field.focus(); field.oninput=()=>document.title="{marker}"+field.textContent+field.value;</script>')
    if kind == "terminal":
        args = [wt,"-w","new","new-tab","-d",folder,"--title",marker,"--suppressApplicationTitle",opencode]
    else:
        args = [edge,"--no-first-run","--disable-first-run-ui","--user-data-dir="+str(folder/"profile"),page.as_uri()]
    proc = subprocess.Popen(args, cwd=folder)
    binding = Bindings("CTRL+SUPER","hold")
    hud = HUD(App())
    await hud.start()
    try:
        async with asyncio.timeout(30):
            while marker not in win32gui.GetWindowText(win32gui.GetForegroundWindow()):
                await asyncio.sleep(.1)
        if kind == "terminal":
            await asyncio.sleep(5)
        target = await binding.target()
        print(kind, "window and child", [win32gui.GetClassName(w) if w else None for w in (target.top,target.address)], flush=True)
        await hud.emit({"state":"starting"})
        await binding.remember_field(target)
        print(kind,"captured", bool(binding.keyboard_field), "same window",target==focused_target(),flush=True)
        e = automation.GetFocusedElement()
        print(kind,"UIA",e.CurrentClassName,e.CurrentControlType,e.CurrentIsEnabled,e.CurrentIsPassword, "hasValue",e.GetCurrentPropertyValue(30043),"readOnly",e.GetCurrentPropertyValue(30046),flush=True)
        await hud.emit({"state":"processing"})
        sent = await binding.insert(phrase,target,auto_copy=False)
        print(kind,"dispatched",sent,flush=True)
        if kind == "terminal":
            def text():
                elem = automation.GetFocusedElement()
                pattern = elem.GetCurrentPattern(10014).QueryInterface(uia.IUIAutomationTextPattern)
                return pattern.DocumentRange.GetText(-1)
        else:
            def text():
                return win32gui.GetWindowText(target.top)
        for _ in range(20):
            if phrase in text():
                print(kind, "text verified",flush=True)
                return True
            await asyncio.sleep(.1)
        if kind == "terminal":
            print("Runner test terminal:",ascii(text()[:650]),flush=True)
        return False
    finally:
        await hud.close()
        window = win32gui.GetForegroundWindow()
        if window and marker in win32gui.GetWindowText(window):
            win32gui.PostMessage(window,win32con.WM_CLOSE,0,0)
        if proc.poll() is None:
            proc.terminate()


async def main():
    failed = []
    for kind in ("textarea","contenteditable","terminal"):
        folder = Path(tempfile.mkdtemp())
        try:
            if await test_app(kind,folder):
                continue
        except Exception:
            traceback.print_exc()
        failed.append(kind)
    assert not failed, failed


asyncio.run(main())
