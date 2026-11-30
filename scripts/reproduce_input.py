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
from types import SimpleNamespace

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
wt = next((root / "terminal").rglob("WindowsTerminal.exe"), None)
opencode = next((root / "opencode").rglob("opencode.exe"), None)


async def test_app(kind, folder):
    browser, _, control = kind.partition("-")
    marker = "CaelumTest" + uuid.uuid4().hex
    phrase = "dictated sample"
    page = folder / "index.html"
    field = '<textarea autofocus id="field"></textarea>' if control == "textarea" else '<div contenteditable="true" tabindex="0" id="field"></div>'
    page.write_text(f'<title>{marker}</title><style>#field{{position:fixed;inset:0;width:100%;height:100%;}}</style>{field}<script>field.focus(); field.oninput=()=>document.title="{marker}"+(field.value??field.textContent);</script>')
    chrome = Path(os.environ["ProgramFiles"]) / "Google/Chrome/Application/chrome.exe"
    profile = folder/"profile"
    def cdp(action):
        return subprocess.check_output(["node", Path(__file__).with_name("qa_browser.mjs"),
                                        action, profile, page.as_uri()],text=True,timeout=22).strip()

    def wd(method,path,body=None):
        data = json.dumps(body).encode() if body is not None else None
        req=urllib.request.Request("http://127.0.0.1:4444"+path,data=data,method=method,headers={"Content-Type":"application/json"})
        try:
            return json.load(urllib.request.urlopen(req,timeout=30))["value"]
        except urllib.error.HTTPError as exc:
            print("WebDriver setup", path,exc.read()[:900],flush=True)
            raise

    if browser == "zen":
        zen = next((root / "zen").rglob("zen.exe"))
        driver = next((root/"gecko").rglob("geckodriver.exe"))
        args = [driver,"--port","4444"]
    elif browser == "aside":
        parents = [Path(os.environ["LOCALAPPDATA"]) / "Programs",Path(os.environ["LOCALAPPDATA"]) / "Aside",Path(os.environ["PROGRAMFILES"]) / "Aside"]
        choices = [p for parent in parents for p in parent.rglob("aside.exe")]
        print("Aside paths", [str(p) for p in choices],flush=True)
        aside = next((p for p in choices if p.parent.name == "Application"),choices[0])
        args = [aside,"--remote-debugging-port=0", "--no-first-run", "--user-data-dir="+str(folder/"profile"),"about:blank"]
    elif kind == "terminal":
        args = [wt,"-w","new","new-tab","-d",folder,"--title",marker,"--suppressApplicationTitle",opencode]
    else:
        args = [chrome if browser=="chrome" else edge,"--remote-debugging-port=0","--no-first-run","--disable-first-run-ui","--user-data-dir="+str(folder/"profile"),"about:blank"]
    proc = subprocess.Popen(args, cwd=folder)
    binding = Bindings("CTRL+SUPER","hold")
    hud = HUD(App())
    await hud.start()
    try:
        binding.core = SimpleNamespace(hud=hud)
        await binding.install()
        print("Focus observer",binding.focus_observer.is_alive(),flush=True)
        if browser == "zen":
            await asyncio.sleep(.5)
            prefs={"zen.welcome-screen.seen":True,"browser.aboutwelcome.enabled":False,"browser.shell.checkDefaultBrowser":False}
            sess=await asyncio.to_thread(wd,"POST","/session",{"capabilities":{"alwaysMatch":{"moz:firefoxOptions":{"binary":str(zen),"prefs":prefs}}}})
            endpoint="/session/"+sess["sessionId"]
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
            async with asyncio.timeout(12):
                while "q" not in await asyncio.to_thread(read):
                    if browser != "zen":
                        await asyncio.to_thread(cdp,"focus")
                    win32api.keybd_event(ord("Q"),0,0,0)
                    win32api.keybd_event(ord("Q"),0,2,0)
                    await asyncio.sleep(.16)
        if kind=="aside-click":
            w=win32gui.GetForegroundWindow()
            _,_,width,height=win32gui.GetClientRect(w)
            p=win32gui.ClientToScreen(w,(width//2,height//2))
            win32api.SetCursorPos(p)
            win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN,0,0)
            win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP,0,0)
            await asyncio.sleep(.15)
        win32api.keybd_event(0xA2,0,0,0)
        win32api.keybd_event(0x5B,0,0,0)
        await asyncio.sleep(.1)
        target = await binding.target()
        print(kind, "window and child", [win32gui.GetClassName(w) if w else None for w in (target.top,target.address)], flush=True)
        await hud.emit({"state":"starting"})
        await binding.remember_field(target)
        print(kind,"captured", bool(binding.keyboard_lookup), "same window",target==focused_target(),flush=True)
        await asyncio.sleep(.25)
        win32api.keybd_event(0x5B,0,2,0)
        win32api.keybd_event(0xA2,0,2,0)
        await asyncio.sleep(.7)
        await hud.emit({"state":"processing"})
        sent = await binding.insert(phrase,target,auto_copy=False)
        print(kind,"dispatched",sent,"initial/current generation",binding.press_generation,binding.focus_generation, "field",await binding.keyboard_lookup,flush=True)
        automation = CreateObject(uia.CUIAutomation, interface=uia.IUIAutomation)
        if browser == "zen":
            import ctypes.wintypes as wt_types
            from caelum.windows_desktop import GuiThreadInfo
            gui=GuiThreadInfo()
            gui.size=ctypes.sizeof(gui)
            tid=win32process.GetWindowThreadProcessId(target.top)[0]
            ctypes.windll.user32.GetGUIThreadInfo(tid,ctypes.byref(gui))
            print("Zen system caret",gui.caret,gui.rect.left,gui.rect.top,gui.rect.right,gui.rect.bottom,flush=True)
            def describe(e):
                return [e.CurrentControlType,e.CurrentClassName, str(e.CurrentAutomationId)[:50],e.CurrentHasKeyboardFocus, {p:str(e.GetCurrentPropertyValue(p))[:80] for p in (30043,30046,30149,30093,30095,30096,30101)},list(e.GetRuntimeId())]
            e = automation.GetFocusedElement()
            print("Zen focused",describe(e),flush=True)
            root_element=automation.ElementFromHandle(target.top)
            for prop,val in [(30008,True),(30011,"field")]:
                matches2=root_element.FindAll(4,automation.CreatePropertyCondition(prop,val))
                for j in range(min(matches2.Length,12)):
                    print("Zen child",prop,describe(matches2.GetElement(j)),flush=True)
            try:
                active_rng=e.GetCurrentPattern(10024)
                if active_rng:
                    active, caret=active_rng.QueryInterface(uia.IUIAutomationTextPattern2).GetCaretRange()
                    print("Zen caret active,range",active,bool(caret),flush=True)
                    if caret:
                        print("Zen caret element",caret.GetAttributeValue(40015),describe(caret.GetEnclosingElement()),flush=True)
            except Exception as err:
                print("Zen caret error",repr(err)[:300],flush=True)
            try:
                pattern=e.GetCurrentPattern(10014).QueryInterface(uia.IUIAutomationTextPattern)
                sels=pattern.GetSelection()
                print("Zen selection count",sels.Length,flush=True)
                for j in range(sels.Length):
                    rng=sels.GetElement(j)
                    print("Zen range",rng.GetAttributeValue(40015),describe(rng.GetEnclosingElement()),flush=True)
            except Exception as err:
                print("Zen ranges",str(err)[:200],flush=True)
        if not sent and browser=="aside":
            clients=[target.top]
            win32gui.EnumChildWindows(target.top,lambda w,_:clients.append(w) if win32gui.IsWindowVisible(w) else None,None)
            for host in clients:
                ae=automation.ElementFromHandle(host)
                for prop,value in [(30008,True),(30011,"field")]:
                    elements=ae.FindAll(7,automation.CreatePropertyCondition(prop,value))
                    for j in range(min(10,elements.Length)):
                        el=elements.GetElement(j)
                        print("Aside tree",host,win32gui.GetClassName(host),prop,el.CurrentClassName,el.CurrentControlType,el.CurrentAutomationId,el.CurrentHasKeyboardFocus,el.CurrentIsOffscreen,el.GetCurrentPropertyValue(30149),el.GetCurrentPropertyValue(30046),list(el.GetRuntimeId()),flush=True)
        if not sent:
            return False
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
        print("test windows",ascii(windows),flush=True)
        print("last window",kind,ascii(win32gui.GetWindowText(win32gui.GetForegroundWindow())[:110]), "process",proc.poll(),flush=True)
        if browser=="zen" and "endpoint" in locals():
            try: wd("DELETE",endpoint)
            except Exception: pass
        await binding.remove()
        await hud.close()
        window = win32gui.GetForegroundWindow()
        if window and marker in win32gui.GetWindowText(window):
            win32gui.PostMessage(window,win32con.WM_CLOSE,0,0)
        if proc.poll() is None:
            proc.terminate()


async def main():
    failed = []
    for kind in ("aside-contenteditable","aside-click","aside-contenteditable","aside-click"):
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
