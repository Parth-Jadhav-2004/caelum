import asyncio
import os
import subprocess
import tempfile
import traceback
import uuid
import ctypes
from pathlib import Path

import win32api
import win32con
import win32gui
from comtypes.client import CreateObject
from caelum import windows_input
from caelum.config import App
from caelum.windows_desktop import Bindings, HUD, focused_target

root = Path(os.environ["RUNNER_TEMP"])
uia = windows_input.automation_types()

edge = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/Edge/Application/msedge.exe"
wt = next((root / "terminal").rglob("WindowsTerminal.exe"))
opencode = next((root / "opencode").rglob("opencode.exe"))


async def test_app(kind, folder):
    browser, _, control = kind.partition("-")
    marker = "CaelumTest" + uuid.uuid4().hex
    phrase = "dictated sample"
    page = folder / "index.html"
    field = '<textarea autofocus id="field"></textarea>' if control == "textarea" else '<div contenteditable="true" tabindex="0" id="field"></div>'
    page.write_text(f'<title>{marker}</title><style>#field{{position:fixed;inset:0;width:100%;height:100%;}}</style>{field}<script>field.focus(); field.oninput=()=>document.title="{marker}"+field.textContent+field.value;</script>')
    chrome = Path(os.environ["ProgramFiles"]) / "Google/Chrome/Application/chrome.exe"
    if browser == "zen":
        zen = next((root / "zen").rglob("zen.exe"))
        profile = folder / "profile"
        profile.mkdir()
        (profile/"user.js").write_text('user_pref("browser.shell.checkDefaultBrowser",false); user_pref("browser.aboutwelcome.enabled",false); user_pref("zen.welcome-screen.seen",true);')
        args = [zen,"-no-remote","-wait-for-browser","-profile",profile,page.as_uri()]
    elif browser == "aside":
        parents = [Path(os.environ["LOCALAPPDATA"]) / "Programs",Path(os.environ["LOCALAPPDATA"]) / "Aside",Path(os.environ["PROGRAMFILES"]) / "Aside"]
        choices = [p for parent in parents for p in parent.rglob("aside.exe")]
        print("Aside paths", [str(p) for p in choices],flush=True)
        aside = next((p for p in choices if p.parent.name == "Application"),choices[0])
        args = [aside, "--no-first-run", "--user-data-dir="+str(folder/"profile"),page.as_uri()]
    elif kind == "terminal":
        args = [wt,"-w","new","new-tab","-d",folder,"--title",marker,"--suppressApplicationTitle",opencode]
    else:
        args = [chrome if browser=="chrome" else edge,"--no-first-run","--disable-first-run-ui","--user-data-dir="+str(folder/"profile"),page.as_uri()]
    proc = subprocess.Popen(args, cwd=folder)
    binding = Bindings("CTRL+SUPER","hold")
    hud = HUD(App())
    await hud.start()
    async def pump():
        while True:
            win32gui.PumpWaitingMessages()
            await asyncio.sleep(.01)
    pumping = asyncio.create_task(pump())
    try:
        async with asyncio.timeout(22):
            while marker not in win32gui.GetWindowText(win32gui.GetForegroundWindow()):
                windows = []
                win32gui.EnumWindows(lambda w, _: windows.append(w) if win32gui.IsWindowVisible(w) else None, None)
                for w in windows:
                    if marker in win32gui.GetWindowText(w):
                        win32api.keybd_event(18,0,0,0)
                        win32api.keybd_event(18,0,2,0)
                        win32gui.SetForegroundWindow(w)
                await asyncio.sleep(.1)
        if kind == "terminal":
            await asyncio.sleep(12)
            auto = CreateObject(uia.CUIAutomation,interface=uia.IUIAutomation)
            def preview():
                pat=auto.GetFocusedElement().GetCurrentPattern(10014).QueryInterface(uia.IUIAutomationTextPattern)
                return " ".join(pat.DocumentRange.GetText(-1).split())
            print("OpenCode before",ascii(preview()[-1300:]),flush=True)
            for key in "QQ":
                win32api.keybd_event(ord(key),0,0,0)
                win32api.keybd_event(ord(key),0,2,0)
            await asyncio.sleep(.3)
            print("OpenCode typed baseline",ascii(preview()[-1300:]),flush=True)
        if kind != "terminal":
            hwnd = win32gui.GetForegroundWindow()
            l,t,r,b = win32gui.GetWindowRect(hwnd)
            await asyncio.sleep(1)
            win32api.SetCursorPos(((l+r)//2,(t+b)//2))
            win32api.mouse_event(2,0,0)
            win32api.mouse_event(4,0,0)
            await asyncio.sleep(.2)
            win32api.keybd_event(ord("Q"),0,0,0)
            win32api.keybd_event(ord("Q"),0,2,0)
            async with asyncio.timeout(3):
                while marker+"q" not in win32gui.GetWindowText(hwnd):
                    await asyncio.sleep(.05)
        win32api.keybd_event(0xA2,0,0,0)
        win32api.keybd_event(0x5B,0,0,0)
        await asyncio.sleep(.1)
        target = await binding.target()
        print(kind, "window and child", [win32gui.GetClassName(w) if w else None for w in (target.top,target.address)], flush=True)
        await hud.emit({"state":"starting"})
        await binding.remember_field(target)
        if not binding.keyboard_field:
            for attempt in range(6):
                await asyncio.sleep(.05)
                await binding.remember_field(target)
                if binding.keyboard_field:
                    print("retry found field", attempt+1,flush=True)
                    break
        print(kind,"captured", bool(binding.keyboard_field), "same window",target==focused_target(),flush=True)
        win32api.keybd_event(0x5B,0,2,0)
        win32api.keybd_event(0xA2,0,2,0)
        await asyncio.sleep(.7)
        automation = CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
        e = automation.GetFocusedElement()
        print(kind,"UIA",e.CurrentClassName,e.CurrentControlType,e.CurrentIsEnabled,e.CurrentIsPassword, "hasValue",e.GetCurrentPropertyValue(30043),"readOnly",e.GetCurrentPropertyValue(30046),flush=True)
        real_field_id=windows_input.field_id
        def accepts_textedit(element):
            if element and element.CurrentIsEnabled and not element.CurrentIsPassword and element.GetCurrentPropertyValue(30149) and not element.GetCurrentPropertyValue(30043):
                return tuple(element.GetRuntimeId())
            return real_field_id(element)
        if not binding.keyboard_field and e.GetCurrentPropertyValue(30149):
            windows_input.field_id=accepts_textedit
            await binding.remember_field(target)
            print("textedit pattern admitted",bool(binding.keyboard_field),flush=True)
        print("FIELD META",kind, {p: str(e.GetCurrentPropertyValue(p))[:200] for p in (30003,30021,30040,30043,30090,30092,30101,30102,30119,30149)},flush=True)
        try:
            tp = e.GetCurrentPattern(10024).QueryInterface(uia.IUIAutomationTextPattern2)
            active, caret = tp.GetCaretRange()
            print("CARET",active,caret.GetAttributeValue(40015),flush=True)
        except Exception as exc:
            print("CARET absent",type(exc).__name__,flush=True)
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
            print("Runner test terminal:",ascii(" ".join(text().split())[-1500:]),flush=True)
        return False
    finally:
        windows = []
        win32gui.EnumWindows(lambda w,_: windows.append(win32gui.GetWindowText(w)[:120]) if win32gui.IsWindowVisible(w) else None,None)
        print("test windows",ascii(windows),flush=True)
        print("last window",kind,ascii(win32gui.GetWindowText(win32gui.GetForegroundWindow())[:110]), "process",proc.poll(),flush=True)
        pumping.cancel()
        await asyncio.gather(pumping,return_exceptions=True)
        await hud.close()
        window = win32gui.GetForegroundWindow()
        if window and marker in win32gui.GetWindowText(window):
            win32gui.PostMessage(window,win32con.WM_CLOSE,0,0)
        if proc.poll() is None:
            proc.terminate()


async def main():
    failed = []
    for kind in ("chrome-textarea","chrome-contenteditable","zen-contenteditable","terminal","aside-contenteditable"):
        print("Testing",kind,flush=True)
        folder = Path(tempfile.mkdtemp())
        try:
            if await test_app(kind,folder):
                continue
        except Exception:
            traceback.print_exc()
        failed.append(kind)
    assert not failed, failed


asyncio.run(main())
