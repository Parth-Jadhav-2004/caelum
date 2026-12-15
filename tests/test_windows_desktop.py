import ctypes
import multiprocessing
import sys
import uuid
from types import SimpleNamespace
from unittest.mock import Mock, call, patch

import pytest

if sys.platform == "win32":
    from caelum import windows_desktop as desktop
else:
    pytest.skip("Windows desktop adapter", allow_module_level=True)

win32con = desktop.win32con
win32gui = desktop.win32gui
TEXT = "Dictation \u0928\U0001f680"


def test_only_startup_shortcut_requests_background_launch(monkeypatch):
    import pythoncom
    from caelum import launcher
    from win32com.shell import shell

    monkeypatch.setenv("CAELUM_DESKTOP_EXE", sys.executable)
    for startup, arguments in ((False, ""), (True, "--background")):
        shortcut = launcher.install(None, autostart=startup)
        pythoncom.CoInitialize()
        try:
            link = pythoncom.CoCreateInstance(
                shell.CLSID_ShellLink, None, pythoncom.CLSCTX_INPROC_SERVER, shell.IID_IShellLink
            )
            link.QueryInterface(pythoncom.IID_IPersistFile).Load(str(shortcut))
            assert link.GetArguments() == arguments
        finally:
            pythoncom.CoUninitialize()
    launcher.install(None, autostart=True, enabled=False)
    assert not launcher.entry_path(True).exists()
    assert launcher.entry_path().exists()


async def test_pill_paints_active_states_without_focus_or_clicks_then_closes():
    hud = desktop.HUD(SimpleNamespace(high_contrast=False))
    await hud.start()
    try:
        focus = win32gui.GetForegroundWindow()
        for state in ("starting", "listening", "recording", "processing", "refining"):
            await hud.emit({"state": state, "history": [0.0] * 17})
            assert win32gui.IsWindowVisible(hud.window)
            assert win32gui.GetForegroundWindow() == focus
            assert win32gui.GetWindowLong(hud.window, win32con.GWL_EXSTYLE) & win32con.WS_EX_TRANSPARENT
            assert not ctypes.windll.user32.GetUpdateRect(hud.window, None, False)
        await hud.emit({"state": "success"})
        assert not win32gui.IsWindowVisible(hud.window)
    finally:
        await hud.close()


@pytest.mark.parametrize(("window_class", "terminal"), [
    ("CASCADIA_HOSTING_WINDOW_CLASS", True),
    ("ConsoleWindowClass", True),
    ("Chrome_WidgetWin_1", False),
])
def test_terminal_window_classes(window_class, terminal):
    assert desktop.terminal_window_class(window_class) is terminal


@pytest.fixture
def clipboard(monkeypatch):
    # Even a failing regression test must leave the developer's clipboard alone.
    clipboard = Mock(spec=desktop.win32clipboard)
    clipboard.GetClipboardSequenceNumber.return_value = 17
    monkeypatch.setattr(desktop, "win32clipboard", clipboard)
    return clipboard


@pytest.fixture
def bindings():
    result = desktop.Bindings("CTRL+SUPER", "hold")
    result.core = SimpleNamespace(hud=SimpleNamespace(window=123))
    return result


@pytest.fixture
def control(request, monkeypatch):
    library = ctypes.WinDLL("Msftedit.dll", winmode=0x800)  # System32
    window = win32gui.CreateWindow(getattr(request, "param", "Edit"), "before AFTER",
                                   win32con.ES_MULTILINE, 0, 0, 240, 80, 0, 0, 0, None)
    monkeypatch.setattr(desktop, "focused_target",
                        lambda: SimpleNamespace(top=window, address=window, pid=1, output=""))
    try:
        yield window
    finally:
        win32gui.DestroyWindow(window)
        del library


@pytest.mark.parametrize("control", ["Edit", "RICHEDIT50W"], indirect=True)
async def test_direct_insert_copies_and_replaces_selection(
    bindings, clipboard, control, deliver_correction,
):
    target = await bindings.target()
    win32gui.SendMessage(control, win32con.EM_SETSEL, 7, -1)
    delivered = await deliver_correction(TEXT + "\nupdate the Redmi", target, bindings,
                                         engine="local")
    assert delivered == "inserted"
    assert win32gui.GetWindowText(control) == "before " + TEXT + "\r\nupdate the README"
    assert win32gui.SendMessage(control, win32con.EM_GETLINECOUNT, 0, 0) == 2
    clipboard.SetClipboardText.assert_called_once_with(TEXT + "\nupdate the README", win32con.CF_UNICODETEXT)
    assert win32gui.SendMessage(control, win32con.EM_CANUNDO, 0, 0)


async def test_truncated_dispatch_does_not_copy(bindings, clipboard, control):
    target = await bindings.target()
    win32gui.SendMessage(control, win32con.EM_SETLIMITTEXT, 3, 0)
    win32gui.SendMessage(control, win32con.EM_SETSEL, 0, -1)
    with pytest.raises(RuntimeError, match="full insertion"):
        await bindings.insert(TEXT, target)
    assert win32gui.GetWindowText(control) == TEXT[:3]
    clipboard.SetClipboardText.assert_not_called()


@pytest.mark.parametrize("failure", [
    "focus", "late-focus", "unsupported", "readonly", "ansi", "denied", "no-target",
])
@pytest.mark.parametrize("auto_copy", [True, False])
async def test_failed_dispatch_respects_clipboard_preference(bindings, clipboard, control, monkeypatch, failure, auto_copy):
    target = await bindings.target()
    real_send = win32gui.SendMessageTimeout
    denied = Mock(side_effect=desktop.pywintypes.error(5, "SendMessageTimeout", "denied"))

    def send(window, message, *args):
        if message == win32con.EM_REPLACESEL:
            return denied(window, message, *args)
        return real_send(window, message, *args)

    monkeypatch.setattr(win32gui, "SendMessageTimeout", send)
    if failure in ("focus", "late-focus"):
        other = SimpleNamespace(address=control + 1)
        focus = [target, other] if failure == "late-focus" else [other]
        monkeypatch.setattr(desktop, "focused_target", Mock(side_effect=focus))
    elif failure == "unsupported":
        monkeypatch.setattr(win32gui, "GetClassName", lambda _: "Chrome_WidgetWin_1")
    elif failure == "readonly":
        win32gui.SendMessage(control, win32con.EM_SETREADONLY, 1, 0)
    elif failure == "ansi":
        monkeypatch.setattr(ctypes.windll.user32, "IsWindowUnicode", lambda _: 0)
    elif failure == "no-target":
        target.address = None
    assert not await bindings.insert(TEXT, target, auto_copy=auto_copy)
    assert denied.call_count == int(failure == "denied")
    assert clipboard.mock_calls == [call.GetClipboardSequenceNumber()]


@pytest.mark.parametrize("initial,current", [(17, 18), (0, 0)])
async def test_copy_rechecks_sequence_under_lock(bindings, clipboard, monkeypatch, initial, current):
    monkeypatch.setattr(desktop, "focused_target", lambda: SimpleNamespace(address=None))
    clipboard.GetClipboardSequenceNumber.side_effect = [initial, current]
    clipboard.EnumClipboardFormats.return_value = win32con.CF_UNICODETEXT
    await bindings.target()
    clipboard.OpenClipboard.side_effect = [desktop.pywintypes.error(), None]
    with pytest.raises(RuntimeError, match="changed or unavailable"):
        await bindings.copy_result(TEXT, bindings.clipboard_sequence)
    assert clipboard.mock_calls == [
        call.GetClipboardSequenceNumber(), call.OpenClipboard(123), call.OpenClipboard(123),
        call.GetClipboardSequenceNumber(), *([call.EnumClipboardFormats(0)] if not current else []),
        call.CloseClipboard(),
    ]


async def test_explicit_copy_guards_changes_while_waiting(bindings, clipboard):
    clipboard.GetClipboardSequenceNumber.side_effect = [21, 22, 22, 22]
    with pytest.raises(RuntimeError):
        await bindings.copy_result(TEXT)
    clipboard.EmptyClipboard.assert_not_called()
    await bindings.copy_result(TEXT)
    clipboard.SetClipboardText.assert_called_once_with(TEXT, win32con.CF_UNICODETEXT)


async def test_clipboard_errors_allow_retry(bindings, clipboard):
    clipboard.OpenClipboard.side_effect = desktop.pywintypes.error()
    with pytest.raises(RuntimeError, match="busy"):
        await bindings.copy_result(TEXT, 17)
    clipboard.EmptyClipboard.assert_not_called()
    clipboard.OpenClipboard.side_effect = None
    clipboard.SetClipboardText.side_effect = desktop.pywintypes.error()
    with pytest.raises(RuntimeError, match="unavailable"):
        await bindings.copy_result(TEXT, 17)
    clipboard.CloseClipboard.assert_called_once_with()


def check_private_clipboard():
    import asyncio

    import win32service

    # A separate process and window station give this test its own real clipboard.
    station = win32service.CreateWindowStation(uuid.uuid4().hex, 1, win32con.MAXIMUM_ALLOWED, None)
    station.SetProcessWindowStation()
    private = win32service.CreateDesktop("Test", 0, win32con.MAXIMUM_ALLOWED, None)
    private.SetThreadDesktop()
    clip = desktop.win32clipboard
    window = win32gui.CreateWindow("Edit", "", win32con.ES_AUTOHSCROLL, 0, 0, 240, 40, 0, 0, 0, None)
    target = SimpleNamespace(top=window, address=window, pid=1, output="")
    bindings = desktop.Bindings("CTRL+SUPER", "hold")
    bindings.core = SimpleNamespace(hud=SimpleNamespace(window=window))
    rich = clip.RegisterClipboardFormat("HTML Format")
    try:
        with patch.object(desktop, "focused_target", return_value=target):
            for multiple_formats in [False, True]:
                at_press = asyncio.run(bindings.target())
                if multiple_formats:  # Simulate a rich copy made during dictation.
                    clip.OpenClipboard(window)
                    try:
                        clip.EmptyClipboard()
                        clip.SetClipboardText("example", win32con.CF_UNICODETEXT)
                        clip.SetClipboardData(rich, b"<b>example</b>\0")
                    finally:
                        clip.CloseClipboard()
                sequence = clip.GetClipboardSequenceNumber()
                assert asyncio.run(bindings.insert(TEXT, at_press, auto_copy=False))
                assert clip.GetClipboardSequenceNumber() == sequence
                clip.OpenClipboard(window)
                try:
                    if multiple_formats:
                        assert clip.GetClipboardData(win32con.CF_UNICODETEXT) == "example"
                        assert clip.GetClipboardData(rich).startswith(b"<b>example</b>\0")
                    else:
                        assert clip.EnumClipboardFormats(0) == 0
                finally:
                    clip.CloseClipboard()
                if not multiple_formats:
                    # The first manual paste on a fresh window station starts at sequence zero.
                    assert not asyncio.run(bindings.insert(TEXT, SimpleNamespace(address=None)))
                    assert clip.GetClipboardSequenceNumber() == sequence
            published = asyncio.run(bindings.copy_result("- One\n- Two", for_paste=True))
            assert clip.GetClipboardOwner() == window
            assert published == clip.GetClipboardSequenceNumber()
    finally:
        win32gui.DestroyWindow(window)


def test_preserves_empty_and_multiformat_windows_clipboard():
    worker = multiprocessing.get_context("spawn").Process(target=check_private_clipboard)
    worker.start()
    try:
        worker.join(15)
        assert worker.exitcode == 0
    finally:
        if worker.is_alive():
            worker.kill()
            worker.join()


@pytest.mark.parametrize("window_class,element_class,element_type", [
    ("Chrome_RenderWidgetHostHWND", "", 50004),
    ("MozillaWindowClass", "", 50004),
    ("Windows.UI.Input.InputSite.WindowClass", "TermControl", 50032),
    ("ConsoleWindowClass", "", 50032),
])
async def test_keyboard_delivery_preserves_clipboard(bindings, clipboard, control, monkeypatch,
                                                     window_class, element_class, element_type):
    from caelum import windows_input as keyboard

    element = SimpleNamespace(CurrentIsPassword=False, CurrentIsEnabled=True,
                              CurrentClassName=element_class, CurrentControlType=element_type,
                              GetCurrentPropertyValue=lambda key: key == 30043,
                              GetRuntimeId=lambda: [42, 7])
    monkeypatch.setattr(win32gui, "GetClassName", lambda _: window_class)
    monkeypatch.setattr(keyboard, "focused_field", lambda **_: keyboard.field_id(element))
    monkeypatch.setattr(desktop.win32api, "GetAsyncKeyState", lambda _: 0)
    events = []

    def send(count, inputs, size):
        assert size == (40 if ctypes.sizeof(ctypes.c_void_p) == 8 else 28)
        for event in inputs:
            assert event.type == 1 and event.data.key.vk == 0
            events.append((event.data.key.scan, event.data.key.flags))
        return count

    monkeypatch.setattr(ctypes.windll.user32, "SendInput", send)
    target = await bindings.target()
    await bindings.remember_field(target)
    assert await bindings.insert(TEXT, target, auto_copy=False)
    units = memoryview(TEXT.encode("utf-16-le")).cast("H")
    assert events == [(unit, flags) for unit in units for flags in (4, 6)]
    assert clipboard.mock_calls == [call.GetClipboardSequenceNumber()]


@pytest.mark.parametrize("text_edit,readonly,password,enabled,accepted", [
    (True, False, False, True, True), (False, False, False, True, False),
    (True, True, False, True, False), (True, False, True, True, False),
    (True, False, False, False, False),
])
def test_contenteditable_group_requires_editability(text_edit, readonly, password, enabled, accepted):
    from caelum.windows_input import field_id

    properties = {30149: text_edit, 30043: readonly, 30046: readonly}
    group = SimpleNamespace(CurrentClassName="", CurrentControlType=50026, CurrentIsEnabled=enabled,
                            CurrentIsPassword=password, GetCurrentPropertyValue=properties.get,
                            GetRuntimeId=lambda: [42, 7])
    assert field_id(group) == ((42, 7) if accepted else None)


@pytest.mark.parametrize("active,readonly,expected", [(True, False, (42, 7)), (False, False, None),
                                                       (True, True, None), (True, None, None)])
def test_group_requires_a_writable_active_caret(active, readonly, expected):
    from caelum import windows_input as keyboard

    caret = Mock(GetAttributeValue=Mock(return_value=readonly))
    pattern = Mock(GetCaretRange=Mock(return_value=(active, caret)))
    element = SimpleNamespace(CurrentClassName="", CurrentControlType=50026, CurrentIsEnabled=True,
                              CurrentIsPassword=False, CurrentHasKeyboardFocus=True,
                              GetCurrentPropertyValue=lambda key: key == 30119,
                              GetCurrentPattern=lambda _: Mock(QueryInterface=Mock(return_value=pattern)),
                              GetRuntimeId=lambda: [42, 7])
    assert keyboard.field_id(element) == expected


@pytest.mark.parametrize("second_id,expected", [((42, 7), (42, 7)), ((42, 8), None)])
async def test_gecko_caret_can_appear_after_focus_only_in_original_group(monkeypatch, second_id, expected):
    import asyncio

    from caelum import windows_input as keyboard

    def group(identity):
        return SimpleNamespace(CurrentIsPassword=False, CurrentIsEnabled=True, CurrentClassName="",
                               CurrentControlType=50026, GetRuntimeId=lambda: identity)

    client = Mock(GetFocusedElement=Mock(side_effect=[group((42, 7)), group(second_id)]))
    monkeypatch.setattr(keyboard, "CreateObject", lambda *args, **kwargs: client)
    monkeypatch.setattr(keyboard, "automation_types", Mock())
    monkeypatch.setattr(keyboard, "field_id", Mock(side_effect=[None, second_id]))
    monkeypatch.setattr(win32gui, "GetForegroundWindow", lambda: 17)
    monkeypatch.setattr(win32gui, "GetClassName", lambda _: "MozillaWindowClass")
    assert await asyncio.to_thread(keyboard.focused_field, top=17, wait_for_tree=True) == expected


async def test_next_recording_discards_pending_field_lookup(bindings, clipboard, control, monkeypatch):
    import asyncio

    started = asyncio.Event()

    async def slow_lookup(target, name):
        started.set()
        await asyncio.Future()

    monkeypatch.setattr(win32gui, "GetClassName", lambda _: "MozillaWindowClass")
    monkeypatch.setattr(bindings, "identify_field", slow_lookup)
    await bindings.remember_field(await bindings.target())
    old_lookup = bindings.keyboard_lookup
    await asyncio.wait_for(started.wait(), 1)
    await bindings.target()
    assert bindings.keyboard_lookup is None
    with pytest.raises(asyncio.CancelledError):
        await old_lookup


@pytest.mark.parametrize("focus_events,accepted", [
    ([], True), ([(42, 7)] * 3, True), ([(42, 8)], False),
    ([(42, 8), (42, 7)], False), ([None], False),
])
async def test_slow_lookup_ignores_shortcut_release_and_detects_focus_change(
    bindings, clipboard, control, monkeypatch, focus_events, accepted
):
    from caelum import windows_input as keyboard

    monkeypatch.setattr(win32gui, "GetClassName", lambda _: "MozillaWindowClass")

    bindings.focus_changed((42, 7))

    def probe(**_):
        for identity in focus_events:
            bindings.focus_changed(identity)
        return (42, 7)

    monkeypatch.setattr(keyboard, "focused_field", probe)
    await bindings.remember_field(await bindings.target())
    identity = await bindings.keyboard_lookup
    assert identity == (((42, 7), False) if accepted else None)


@pytest.mark.parametrize("identities,expected", [([(42, 7)], (42, 7)), ([(42, 7), (42, 8)], None),
                                                ([(42, 7), None], None), ([], None)])
@pytest.mark.parametrize("renderer_children", [True, False])
def test_renderer_requires_one_focused_editable_field(monkeypatch, identities, expected, renderer_children):
    from caelum import windows_input as keyboard

    client = Mock()
    handles = list(range(1, len(identities) + 1)) if renderer_children else []
    def enumerate_children(top, callback, data):
        assert top == 17
        for handle in handles:
            callback(handle, data)

    def from_handle(window):
        ids = identities if window == 17 else [identities[window - 1]]
        elements = [SimpleNamespace(CurrentIsOffscreen=False, identity=identity) for identity in ids]
        return Mock(FindAll=Mock(return_value=SimpleNamespace(Length=len(elements), GetElement=elements.__getitem__)))

    client.ElementFromHandle.side_effect = from_handle
    monkeypatch.setattr(keyboard, "field_id", lambda element: element.identity)
    monkeypatch.setattr(win32gui, "EnumChildWindows", enumerate_children)
    monkeypatch.setattr(win32gui, "IsWindowVisible", lambda _: True)
    monkeypatch.setattr(win32gui, "GetClassName", lambda _: "Chrome_RenderWidgetHostHWND")
    assert keyboard.renderer_field(client, 17) == expected
    client.CreatePropertyCondition.assert_called_once_with(30008, True)


async def test_focus_event_during_keyboard_lookup_stops_before_the_next_key(
    bindings, clipboard, control, monkeypatch
):
    keyboard = bindings.keyboard
    field = (42, 7)
    monkeypatch.setattr(win32gui, "GetClassName", lambda _: "Chrome_RenderWidgetHostHWND")
    monkeypatch.setattr(desktop.win32api, "GetAsyncKeyState", lambda _: 0)
    monkeypatch.setattr(keyboard, "focused_field", lambda **_: field)
    sent = Mock(return_value=True)
    monkeypatch.setattr(keyboard, "send_character", sent)
    bindings.focus_changed(field)
    target = await bindings.target()
    await bindings.remember_field(target)
    await bindings.keyboard_lookup

    def snapshot(**_):
        if sent.called:
            # The renderer still reports the original field while the independent
            # focus observer has already seen the second field.
            bindings.focus_changed((42, 8))
        return field

    monkeypatch.setattr(keyboard, "focused_field", snapshot)
    with pytest.raises(RuntimeError, match="stopped"):
        await bindings.insert("!X", target, auto_copy=False)
    sent.assert_called_once_with("!")


@pytest.mark.parametrize("failure", ["field", "auto-advance", "window", "modifier", "newline", "tab", "blocked", "partial"])
async def test_keyboard_stops_or_recovers(bindings, clipboard, control, monkeypatch, failure):
    from caelum import windows_input as keyboard

    monkeypatch.setattr(win32gui, "GetClassName", lambda _: "Chrome_RenderWidgetHostHWND")
    monkeypatch.setattr(keyboard, "focused_field", lambda **_: (42, 7))
    target = await bindings.target()
    await bindings.remember_field(target)
    await bindings.keyboard_lookup
    if failure == "field":
        monkeypatch.setattr(keyboard, "focused_field", lambda **_: (42, 8))
    if failure == "auto-advance":
        monkeypatch.setattr(keyboard, "focused_field", Mock(side_effect=[(42, 7), (42, 8)]))
    if failure == "window":
        monkeypatch.setattr(desktop, "focused_target", lambda: None)
    monkeypatch.setattr(desktop.win32api, "GetAsyncKeyState", lambda _: 0x8000 if failure == "modifier" else 0)
    send = Mock(side_effect=[True, False] if failure == "partial" else None, return_value=failure == "auto-advance")
    monkeypatch.setattr(keyboard, "send_character", send)
    text = {"newline": "first\nsecond", "tab": "first\tsecond"}.get(failure, TEXT)
    if failure in ("partial", "auto-advance"):
        with pytest.raises(RuntimeError, match="stopped"):
            await bindings.insert(text, target, auto_copy=False)
        assert send.call_args_list == [call(char) for char in (TEXT[:2] if failure == "partial" else TEXT[:1])]
    else:
        assert not await bindings.insert(text, target, auto_copy=False)
        assert send.call_count == int(failure == "blocked")
    assert clipboard.mock_calls == [call.GetClipboardSequenceNumber()]



def test_legacy_dictionary_saves_unicode_in_utf8(tmp_path, monkeypatch):
    from caelum.config import load, save

    path = tmp_path / "settings.toml"
    path.write_bytes('[cleanup]\nreplacements = { "cafe" = "café" }\n'.encode("cp1252"))
    monkeypatch.setattr("caelum.config.locale.getencoding", lambda: "cp1252")
    config = load(path)
    assert not config.cleanup.online_replacements
    config.cleanup.replacements["read me"] = "README 日本語"
    save(config, path)
    assert "README 日本語" in path.read_bytes().decode("utf-8")
    assert load(path).cleanup.replacements == {"cafe": "café", "read me": "README 日本語"}


@pytest.mark.parametrize("change", ["none", "field", "focus-event", "clipboard", "owner", "modifier"])
@pytest.mark.parametrize("words", ["A complete sentence.", "- One\n- Two"])
async def test_paste_is_one_gesture_after_focus_and_clipboard_checks(
    bindings, clipboard, control, monkeypatch, change, words
):
    import asyncio

    target = await bindings.target()
    monkeypatch.setattr(win32gui, "GetClassName", lambda _: "Chrome_RenderWidgetHostHWND")
    bindings.keyboard_lookup = asyncio.create_task(asyncio.sleep(0, result=((42,), False)))
    def focused_field(**_):
        if clipboard.SetClipboardText.called:
            if change == "focus-event":
                bindings.focus_changed((99,))
            elif change == "field":
                return (99,)
        return (42,)

    monkeypatch.setattr(bindings.keyboard, "focused_field", focused_field)
    clipboard.GetClipboardOwner.return_value = 456 if change == "owner" else bindings.core.hud.window
    clipboard.GetClipboardSequenceNumber.side_effect = [17, 18, 19 if change == "clipboard" else 18]
    monkeypatch.setattr(desktop.win32api, "GetAsyncKeyState", lambda _: 0x8000 if change == "modifier" else 0)
    events = []

    def send(count, inputs, size):
        events.extend((event.data.key.vk, event.data.key.flags) for event in inputs)
        return count

    monkeypatch.setattr(ctypes.windll.user32, "SendInput", send)
    if change in {"clipboard", "owner"}:
        with pytest.raises(RuntimeError, match="Clipboard changed"):
            await bindings.insert(words, target, paste_formatted="\n" in words)
    else:
        assert await bindings.insert(words, target, paste_formatted="\n" in words) is (change == "none")
    clipboard.SetClipboardText.assert_called_once_with(words, win32con.CF_UNICODETEXT)
    clipboard.assert_has_calls([call.CloseClipboard(), call.GetClipboardSequenceNumber()])
    assert events == ([(0x11, 0), (0x56, 0), (0x56, 2), (0x11, 2)] if change == "none" else [])


@pytest.mark.parametrize(("top_class", "child_class"), [
    ("ConsoleWindowClass", None),
    ("CASCADIA_HOSTING_WINDOW_CLASS", "Windows.UI.Input.InputSite.WindowClass"),
    ("ApplicationFrameWindow", "CASCADIA_HOSTING_WINDOW_CLASS"),
])
async def test_formatted_terminal_paste_flattens_submission_separators(
    bindings, clipboard, monkeypatch, top_class, child_class
):
    monkeypatch.setattr(win32gui, "GetForegroundWindow", lambda: 17)
    monkeypatch.setattr(desktop.win32process, "GetWindowThreadProcessId", lambda _: (31, 42))
    monkeypatch.setattr(win32gui, "GetClassName", {17: top_class, 18: child_class}.__getitem__)

    def read_focus(thread, pointer):
        ctypes.cast(pointer, ctypes.POINTER(desktop.GuiThreadInfo)).contents.focus = (
            18 if child_class else None
        )
        return 1

    monkeypatch.setattr(ctypes.windll.user32, "GetGUIThreadInfo", read_focus)
    monkeypatch.setattr(bindings.keyboard, "focused_field", lambda **_: (42, 7))
    target = await bindings.target()
    await bindings.remember_field(target)
    clipboard.GetClipboardOwner.return_value = bindings.core.hud.window
    clipboard.GetClipboardSequenceNumber.side_effect = [17, 18, 18]
    paste = Mock(return_value=True)
    monkeypatch.setattr(bindings.keyboard, "paste_shortcut", paste)
    text = "One\r\nTwo\tThree\u2028Four\x85Five"

    assert await bindings.insert(text, target, auto_copy=False, paste_formatted=True)
    clipboard.SetClipboardText.assert_called_once_with(
        "One Two Three Four Five", win32con.CF_UNICODETEXT
    )
    paste.assert_called_once_with()
