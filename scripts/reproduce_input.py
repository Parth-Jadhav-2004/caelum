import asyncio
import os
import subprocess
import tempfile
import json
import urllib.request
import win32process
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
    profile = folder/"profile"
    def cdp(action):
        return subprocess.check_output(["node", Path(__file__).with_name("qa_browser.mjs"),
                                        action, profile, page.as_uri()],text=True,timeout=22).strip()

    def wd(method,path,body=None):
        data = json.dumps(body).encode() if body is not None else None
        req=urllib.request.Request("http://127.0.0.1:4444"+path,data=data,method=method,headers={"Content-Type":"application/json"})
        return json.load(urllib.request.urlopen(req,timeout=30))["value"]

    if browser == "zen":
        zen = next((root / "zen").rglob("zen.exe"))
        driver = next((root/"gecko").rglob("geckodriver.exe"))
        args = [driver,"--port","4444"]
    elif browser == "aside":
        parents = [Path(os.environ["LOCALAPPDATA"]) / "Programs",Path(os.environ["LOCALAPPDATA"]) / "Aside",Path(os.environ["PROGRAMFILES"]) / "Aside"]
        choices = [p for parent in parents for p in parent.rglob("aside.exe")]
        print("Aside paths", [str(p) for p in choices],flush=True)
        aside = next((p for p in choices if p.parent.name == "Application"),choices[0])
        args = [aside,"--remote-debugging-port=0", "--no-first-run", "--user-data-dir="+str(folder/"profile"),page.as_uri()]
    elif kind == "terminal":
        args = [wt,"-w","new","new-tab","-d",folder,"--title",marker,"--suppressApplicationTitle",opencode]
    else:
        args = [chrome if browser=="chrome" else edge,"--remote-debugging-port=0","--no-first-run","--disable-first-run-ui","--user-data-dir="+str(folder/"profile"),page.as_uri()]
    proc = subprocess.Popen(args, cwd=folder)
    real_read = windows_input.field_id
    def traced(element):
        result = real_read(element)
        print("worker element",kind,element.CurrentClassName,element.CurrentControlType,
              element.GetCurrentPropertyValue(30149),bool(result),flush=True)
        return result
    windows_input.field_id = traced
    binding = Bindings("CTRL+SUPER","hold")
    hud = HUD(App())
    await hud.start()
    try:
        if browser == "zen":
            await asyncio.sleep(.5)
            prefs={"zen.welcome-screen.seen":True,"browser.aboutwelcome.enabled":False,"browser.shell.checkDefaultBrowser":False}
            sess=await asyncio.to_thread(wd,"POST","/session",{"capabilities":{"alwaysMatch":{"moz:firefoxOptions":{"binary":str(zen),"prefs":prefs}}}})
            endpoint="/session/"+sess["sessionId"]
            window = wd("POST",endpoint+"/window/new",{"type":"window"})
            wd("POST",endpoint+"/window",{"handle":window["handle"]})
            await asyncio.to_thread(wd,"POST",endpoint+"/url",{"url":page.as_uri()})
            def zen_script(source):
                return wd("POST",endpoint+"/execute/sync",{"script":source,"args":[]})
            zen_script('window.focus(); document.getElementById("field").focus()')
        elif kind != "terminal":
            await asyncio.to_thread(cdp,"prepare")

        def matches(hwnd):
            title=win32gui.GetWindowText(hwnd)
            return marker in title or (browser=="aside" and title=="Aside") or (browser=="zen" and "Zen" in title)

        async with asyncio.timeout(22):
            while not matches(win32gui.GetForegroundWindow()):
                windows = []
                win32gui.EnumWindows(lambda w, _: windows.append(w) if win32gui.IsWindowVisible(w) else None, None)
                for w in windows:
                    if matches(w):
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
            if browser=="zen":
                el=wd("POST",endpoint+"/element",{"using":"css selector","value":"#field"})
                wd("POST",endpoint+"/element/"+next(iter(el.values()))+"/click",{})
                print("Zen page",zen_script("return [location.href,document.title,document.activeElement.id,document.hasFocus()]"),flush=True)
                read=lambda: zen_script('return field.value ?? field.textContent')
            else:
                await asyncio.to_thread(cdp,"focus")
                read=lambda: cdp("read")
            await asyncio.sleep(.2)
            win32api.keybd_event(ord("Q"),0,0,0)
            win32api.keybd_event(ord("Q"),0,2,0)
            async with asyncio.timeout(4):
                while "q" not in await asyncio.to_thread(read):
                    await asyncio.sleep(.08)
        win32api.keybd_event(0xA2,0,0,0)
        win32api.keybd_event(0x5B,0,0,0)
        await asyncio.sleep(.1)
        target = await binding.target()
        print(kind, "window and child", [win32gui.GetClassName(w) if w else None for w in (target.top,target.address)], flush=True)
        if browser in ("aside","zen"):
            auto_probe=CreateObject(uia.CUIAutomation,interface=uia.IUIAutomation)
            focus_cond=auto_probe.CreatePropertyCondition(30008,True)
            def inspect_hwnd(w, _=None):
                e=auto_probe.ElementFromHandle(w)
                found=e.FindAll(7,focus_cond)
                meta=lambda v: [v.CurrentClassName,v.CurrentControlType,v.GetCurrentPropertyValue(30149),v.GetCurrentPropertyValue(30043), v.GetCurrentPropertyValue(30102)]
                print("HANDLE",kind,win32gui.GetClassName(w),"UIA",meta(e),"focused children",[meta(found.GetElement(i)) for i in range(min(5,found.Length))],flush=True)
            inspect_hwnd(target.top)
            win32gui.EnumChildWindows(target.top,inspect_hwnd,None)
            from caelum.windows_desktop import GuiThreadInfo
            info=GuiThreadInfo()
            info.size=ctypes.sizeof(info)
            thread,pid=win32process.GetWindowThreadProcessId(target.top)
            ctypes.windll.user32.GetGUIThreadInfo(thread,ctypes.byref(info))
            print("CARET HWND",info.caret,flush=True)
        await hud.emit({"state":"starting"})
        await binding.remember_field(target)
        print(kind,"captured", bool(binding.keyboard_field), "same window",target==focused_target(),flush=True)
        win32api.keybd_event(0x5B,0,2,0)
        win32api.keybd_event(0xA2,0,2,0)
        await asyncio.sleep(.7)
        automation = CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
        e = automation.GetFocusedElement()
        print(kind,"UIA",e.CurrentClassName,e.CurrentControlType,e.CurrentIsEnabled,e.CurrentIsPassword, "hasValue",e.GetCurrentPropertyValue(30043),"readOnly",e.GetCurrentPropertyValue(30046),flush=True)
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
                return read()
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
        windows_input.field_id = real_read
        print("test windows",ascii(windows),flush=True)
        print("last window",kind,ascii(win32gui.GetWindowText(win32gui.GetForegroundWindow())[:110]), "process",proc.poll(),flush=True)
        await hud.close()
        window = win32gui.GetForegroundWindow()
        if window and marker in win32gui.GetWindowText(window):
            win32gui.PostMessage(window,win32con.WM_CLOSE,0,0)
        if proc.poll() is None:
            proc.terminate()


async def main():
    failed = []
    for kind in ("aside-contenteditable","zen-contenteditable"):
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
