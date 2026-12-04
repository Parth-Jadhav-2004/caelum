"""Desktop boundary tests use temporary XDG roots and never touch real microphones."""

import ast
import asyncio
import hashlib
import json
import os
import sys
from dataclasses import asdict
from pathlib import Path
from unittest.mock import AsyncMock, Mock

import pytest
from caelum.config import Config, load, save
from caelum.desktop_services import SettingsBusy
from caelum.ipc_contract import MODEL_PROGRESS, STATUS, matches
from caelum.onboarding import Progress
from caelum.sidecar import Backend


def test_rust_event_fixtures_cover_sidecar_emitters():
    root = Path(__file__).resolve().parents[1]
    tree = ast.parse((root / "python/caelum/sidecar.py").read_text(encoding="utf-8"))
    emitted = set()
    for call in (node for node in ast.walk(tree) if isinstance(node, ast.Call)):
        if ((isinstance(call.func, ast.Name) and call.func.id == "emit")
                or (isinstance(call.func, ast.Attribute) and call.func.attr == "emit")):
            emitted.add(ast.literal_eval(call.args[0]))

    fixture = root / "tests/fixtures/sidecar-events.json"
    frames = json.loads(fixture.read_text(encoding="utf-8"))
    assert {frame["event"] for frame in frames} == emitted
    for frame in frames:
        if frame["event"] == "model-download":
            assert matches(MODEL_PROGRESS, frame["data"])
        elif frame["event"] == "status":
            assert matches(STATUS, frame["data"])


@pytest.fixture
def backend(tmp_path):
    path = tmp_path / "settings.toml"
    save(Config(), path)
    return Backend(path)


@pytest.mark.parametrize("reduced_motion", [True, False])
@pytest.mark.parametrize("changed", [None, "microphone", "provider"])
async def test_bootstrap_resumes_legacy_setup_only_for_matching_settings(backend, monkeypatch, reduced_motion, changed):
    monkeypatch.setattr("caelum.credentials.describe", lambda _: {})
    config = load(backend.path)
    # Reproduce the fingerprint written by the released version.
    payload = asdict(config)
    del payload["desktop"], payload["cleanup"]["online_replacements"]
    payload["app"]["reduced_motion"] = reduced_motion
    fingerprint = hashlib.sha256(json.dumps(payload, sort_keys=True).encode()).hexdigest()
    checks = ["microphone", "provider", "shortcut"]
    Progress(3, False, checks, fingerprint).save(backend.path)
    if changed == "microphone":
        config.app.microphone = "Another microphone"
    elif changed == "provider":
        config.stt.model = "another-model"
    save(config, backend.path)
    legacy = backend.path.read_text(encoding="utf-8").replace(
        "[app]\n", f"[app]\nreduced_motion = {str(reduced_motion).lower()}\n"
    )
    backend.path.write_text(legacy, encoding="utf-8")

    bootstrap = await backend.dispatch("bootstrap", {})
    assert bootstrap["setup"] == {"stage": 0 if changed else 3, "complete": False}
    assert backend.setup_checks == (set() if changed else set(checks))
    if not changed:
        await backend.dispatch("setup.stage", {"stage": 4})
        resumed = Backend(backend.path)
        assert (await resumed.dispatch("bootstrap", {}))["setup"]["stage"] == 4
        assert resumed.setup_checks == set(checks)
        assert Progress.load(backend.path).fingerprint != fingerprint


async def test_configuration_round_trip_preserves_hidden_values(backend):
    config = load(backend.path)
    config.stt.vocabulary = "Caelum, local words"
    save(config, backend.path)
    result = await backend.dispatch("settings.save", {"config": {"desktop": {"theme": "dark"}}})
    assert result == {"saved": True}
    assert load(backend.path).stt.vocabulary == "Caelum, local words"
    assert load(backend.path).desktop.theme == "dark"
    with pytest.raises(ValueError):
        await backend.dispatch("settings.save", {"config": {"app": {"unknown": 1}}})


async def test_retired_cleanup_style_cannot_be_saved_by_ipc(backend):
    original = backend.path.read_bytes()
    with pytest.raises(ValueError, match="Unknown configuration option"):
        await backend.dispatch("settings.save", {"config": {"cleanup": {"style": "code"}}})
    assert backend.path.read_bytes() == original


async def test_failed_save_preserves_original_config(backend):
    original = backend.path.read_bytes()
    with pytest.raises(ValueError):
        await backend.dispatch("settings.save", {"config": {"desktop": {"retention_days": 0}}})
    assert backend.path.read_bytes() == original


@pytest.mark.parametrize("method", ["service.stop", "shutdown"])
async def test_busy_stop_does_not_discard_without_confirmation(backend, monkeypatch, method):
    monkeypatch.setattr(
        backend,
        "status",
        AsyncMock(return_value={"running": True, "state": "error", "pending_audio": True}),
    )
    stop = AsyncMock()
    monkeypatch.setattr(backend, "stop", stop)
    with pytest.raises(RuntimeError, match="discard"):
        await backend.dispatch(method, {})
    stop.assert_not_awaited()
    await backend.dispatch(method, {"discard": True})
    stop.assert_awaited_once()


async def test_reload_failure_reports_saved_but_not_applied(backend, monkeypatch):
    monkeypatch.setattr(backend, "status", AsyncMock(return_value={"running": True}))
    reload = Mock(side_effect=RuntimeError("Shortcut conflict"))
    monkeypatch.setattr("caelum.sidecar.request", reload)
    result = await backend.dispatch("settings.save", {"config": {"app": {"recording_mode": "toggle"}}})
    assert result == {"saved": True, "warning": "Saved; service not updated: Shortcut conflict"}
    assert load(backend.path).app.recording_mode == "toggle"
    await backend.apply_pending_settings({"running": True, "state": "hidden"})
    reload.assert_called_once_with("reload")


async def test_appearance_only_save_needs_no_daemon(backend, monkeypatch):
    monkeypatch.setattr("caelum.sidecar.request", lambda *args: pytest.fail(f"Unexpected IPC: {args}"))
    config = load(backend.path)
    config.desktop.theme, config.desktop.color_theme, config.desktop.sidebar_visible = "light", "ocean", False
    assert await backend.dispatch("settings.save", {"config": asdict(config)}) == {"saved": True}
    assert load(backend.path) == config


async def test_busy_settings_apply_latest_save_once_idle(backend, monkeypatch):
    status = {"running": True, "state": "recording"}
    monkeypatch.setattr(backend, "status", AsyncMock(return_value=status))
    applied = []

    def reload(action):
        assert action == "reload"
        if status["state"] != "hidden":
            raise SettingsBusy("Finish or cancel dictation")
        applied.append(load(backend.path))

    request = Mock(side_effect=reload)
    monkeypatch.setattr("caelum.sidecar.request", request)
    for patch in ({"app": {"recording_mode": "toggle"}},
                  {"desktop": {"auto_copy": True, "theme": "light"}},
                  {"desktop": {"sidebar_visible": False}}):
        assert await backend.dispatch("settings.save", {"config": patch}) == {"saved": True}
    assert request.call_count == 2
    latest = load(backend.path)
    assert latest.app.recording_mode == "toggle" and latest.desktop.auto_copy
    for state, pending in (("recording", False), ("processing", False), ("error", True)):
        await backend.apply_pending_settings({**status, "state": state, "pending_audio": pending})
    assert request.call_count == 2
    idle_snapshot = {**status, "state": "hidden"}
    await backend.apply_pending_settings(idle_snapshot)  # A new capture beat the idle snapshot.
    assert not applied
    status.update(idle_snapshot)
    await backend.apply_pending_settings(idle_snapshot)
    await backend.apply_pending_settings(idle_snapshot)
    assert applied == [latest]


async def test_onboarding_requires_all_checks_and_upload_consent(backend, monkeypatch):
    with pytest.raises(ValueError):
        await backend.dispatch("setup.finish", {})
    monkeypatch.setattr(backend, "status", AsyncMock(return_value={"running": False}))
    with pytest.raises(ValueError, match="consent"):
        await backend.dispatch("practice", {"consent": False})
    monkeypatch.setattr("caelum.sidecar.validate_providers", AsyncMock())
    await backend.dispatch("setup.validate", {"consent": True})
    backend.setup_checks.update({"microphone", "shortcut", "practice"})
    # Appearance changes do not invalidate successful audio/provider checks.
    await backend.dispatch("settings.save", {"config": {"desktop": {"theme": "dark"}}})
    monkeypatch.setattr(backend, "start", AsyncMock())
    await backend.dispatch("setup.finish", {})
    assert (await backend.dispatch("bootstrap", {}))["setup"]["complete"]


async def test_portable_modifier_only_setup_requires_manual_choice(backend, monkeypatch):
    config = load(backend.path)
    config.app.backend, config.app.hotkey = "portable", "CTRL + SUPER"
    save(config, backend.path)
    backend.setup_checks.update({"provider", "microphone", "practice"})
    monkeypatch.setattr(backend, "start", AsyncMock())
    assert (await backend.dispatch("shortcut.check", {}))["state"] == "manual"
    with pytest.raises(ValueError, match="shortcut"):
        await backend.dispatch("setup.finish", {})
    await backend.dispatch("shortcut.check", {"accept_manual": True})
    await backend.dispatch("setup.finish", {})
    assert (await backend.dispatch("bootstrap", {}))["setup"]["complete"]


async def test_credentials_validated_before_persistence(backend, monkeypatch):
    monkeypatch.setattr("caelum.providers.Providers.models", AsyncMock(return_value=[]))
    store = AsyncMock()
    monkeypatch.setattr("caelum.credentials.store", store)
    with pytest.raises(ValueError, match="model"):
        await backend.dispatch("credentials.store", {"name": "GROQ_API_KEY", "value": "test-only"})
    store.assert_not_called()


async def test_history_schema_and_lifetime_totals_remain_compatible(backend):
    config = load(backend.path)
    backend.history.record("session", "one two three", {"capture_ms": 1000}, config, True, False)
    assert len(await backend.dispatch("history", {})) == 1
    await backend.dispatch("history.delete", {"id": "session"})
    summary = await backend.dispatch("summary", {})
    assert summary["total_words"] == 3 and summary["sessions"] == 0


async def test_json_lines_process_eof_and_unknown_method(tmp_path):
    env = {**os.environ, "CAELUM_CONFIG": str(tmp_path / "settings.toml")}
    process = await asyncio.create_subprocess_exec(
        sys.executable,
        "-m",
        "caelum.sidecar",
        env=env,
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    frames = [
        {"v": 1, "id": 1, "method": "bootstrap"},
        {"v": 1, "id": 2, "method": "not.allowed"},
        {"v": 999, "id": 3, "method": "bootstrap"},
    ]
    stdout, stderr = await asyncio.wait_for(
        process.communicate(b"\n".join(json.dumps(frame).encode() for frame in frames) + b"\n"), 10
    )
    assert process.returncode == 0, stderr.decode()
    replies = {
        frame["id"]: frame for line in stdout.splitlines() if "id" in (frame := json.loads(line))
    }
    assert replies[1]["result"]["version"] == 1
    assert "credentials" in replies[1]["result"]
    assert "Unknown method" in replies[2]["error"]
    assert "Unsupported protocol" in replies[3]["error"]
    assert not any("value" in item for item in replies[1]["result"]["credentials"].values())


async def test_invalid_settings_recover_over_live_json_lines(tmp_path):
    path = tmp_path / "config.toml"
    original = b'[app]\nhotkey = "ctrl+x"\n'
    path.write_bytes(original)
    Progress(4, True).save(path)
    process = await asyncio.create_subprocess_exec(
        sys.executable, "-m", "caelum.sidecar",
        env={**os.environ, "CAELUM_CONFIG": str(path)},
        stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
    )

    async def call(method):
        process.stdin.write(json.dumps({"v": 1, "id": 1, "method": method}).encode() + b"\n")
        await process.stdin.drain()
        while line := await asyncio.wait_for(process.stdout.readline(), 10):
            frame = json.loads(line)
            if frame.get("id") == 1:
                return frame
        pytest.fail("Sidecar exited without a reply")

    try:
        for method in ("bootstrap", "status"):
            assert (await call(method))["error_info"] == {
                "code": "invalid_config", "message": f"Invalid settings file: {path}",
                "retryable": False,
            }
        assert path.read_bytes() == original
        backup = Path((await call("settings.reset_invalid"))["result"]["backup_path"])
        assert backup.parent == path.parent and backup.read_bytes() == original
        if os.name != "nt":
            assert backup.stat().st_mode & 0o077 == 0
        result = (await call("bootstrap"))["result"]
        assert result["setup"] == {"stage": 0, "complete": False}
        assert result["config"] == asdict(Config())
        assert "error" in await call("settings.reset_invalid")
    finally:
        process.stdin.close()
        await asyncio.wait_for(process.wait(), 10)


@pytest.mark.parametrize("contents", [b"[app", b"app = 5", b"\xff"])
async def test_editing_invalid_config_allows_retry_without_reset(backend, contents):
    backend.path.write_bytes(contents)
    with pytest.raises(ValueError):
        await backend.dispatch("bootstrap", {})
    backend.path.write_text('[desktop]\ntheme = "light"\n')
    with pytest.raises(ValueError, match="already valid"):
        await backend.dispatch("settings.reset_invalid", {})
    assert (await backend.dispatch("bootstrap", {}))["config"]["desktop"]["theme"] == "light"
    assert not list(backend.path.parent.glob("*.bak"))


async def test_failed_backup_leaves_invalid_config_and_onboarding(backend, monkeypatch):
    backend.path.write_bytes(b"[broken")
    Progress(4, True).save(backend.path)
    def fail(*args, **kwargs):
        raise OSError("Disk full")
    monkeypatch.setattr("caelum.config.os.fsync", fail)
    with pytest.raises(OSError, match="Disk full"):
        await backend.dispatch("settings.reset_invalid", {})
    assert backend.path.read_bytes() == b"[broken"
    assert Progress.load(backend.path).complete
    assert not list(backend.path.parent.glob("*.bak"))


async def test_supervised_process_terminates_after_grace_deadline(backend, monkeypatch):
    class Process:
        returncode = None
        terminated = False

        async def wait(self):
            if not self.terminated:
                raise TimeoutError()
            return 0

        def terminate(self):
            self.terminated = True

    process = Process()
    backend.process = process
    monkeypatch.setattr("caelum.sidecar.request", lambda _: {})
    await backend.stop()
    assert process.terminated
    assert backend.process is None


@pytest.mark.parametrize("discard", [False, True])
async def test_shutdown_and_eof_do_not_repeat_daemon_teardown(backend, monkeypatch, discard):
    calls = []

    def request(action):
        calls.append(action)
        return {"running": True, "state": "hidden"}

    monkeypatch.setattr("caelum.sidecar.request", request)
    await backend.dispatch("shutdown", {"discard": discard})
    await backend.dispatch("shutdown", {"discard": True})
    await backend.stop()  # sidecar's EOF cleanup
    assert calls == (["shutdown"] if discard else ["status", "prepare-update"])


async def test_slow_update_check_does_not_block_shutdown(tmp_path):
    # Exercise the real JSONL scheduler, rather than calling dispatch serially.
    code = (
        "import time; from caelum import updates; "
        "updates.check = lambda channel: time.sleep(2); "
        "from caelum.sidecar import main; main()"
    )
    process = await asyncio.create_subprocess_exec(
        sys.executable, "-c", code,
        env={**os.environ, "XDG_RUNTIME_DIR": str(tmp_path),
             "CAELUM_CONFIG": str(tmp_path / "settings.toml")},
        stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    try:
        for identifier, method in enumerate(("updates.check", "shutdown"), 1):
            process.stdin.write(json.dumps({"v": 1, "id": identifier, "method": method}).encode() + b"\n")
        await process.stdin.drain()

        async def first_reply():
            while line := await process.stdout.readline():
                frame = json.loads(line)
                if "id" in frame:
                    return frame

        reply = await asyncio.wait_for(first_reply(), 1)
        assert reply == {"v": 1, "id": 2, "result": {"ok": True}}
    finally:
        await asyncio.wait_for(process.communicate(), 5)


async def test_configuration_contract_matches_python_dataclasses():
    import importlib.util

    root = Path(__file__).resolve().parents[1]
    output = root / "src/lib/config.generated.ts"
    previous = output.read_text()
    runtime = root / "src/lib/ipc-contract.generated.json"
    previous_runtime = runtime.read_text()
    spec = importlib.util.spec_from_file_location(
        "generate", root / "scripts/generate-contracts.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    assert output.read_text() == previous
    assert runtime.read_text() == previous_runtime
    assert set(asdict(Config())) == {"app", "stt", "cleanup", "desktop"}


async def test_cancelled_validation_does_not_save_keys(backend, monkeypatch):
    entered = asyncio.Event()

    async def validate(*args, **kwargs):
        entered.set()
        await asyncio.Event().wait()

    monkeypatch.setattr("caelum.sidecar.validate_providers", validate)
    stored = AsyncMock()
    monkeypatch.setattr("caelum.credentials.store", stored)
    task = asyncio.create_task(
        backend.dispatch("setup.validate", {"consent": True, "keys": {"GROQ_API_KEY": "test-only"}})
    )
    await entered.wait()
    await backend.dispatch("sample.cancel", {})
    with pytest.raises(RuntimeError, match="cancelled"):
        await task
    stored.assert_not_called()
    assert "provider" not in backend.setup_checks


async def test_staged_keys_saved_only_after_all_providers_validate(backend, monkeypatch):
    captured = []

    async def validate(config, credential_resolver=None):
        assert credential_resolver("GROQ_API_KEY") == "test-only"
        captured.append("validated")

    def store(name, value):
        captured.append("stored")
        return "file"

    monkeypatch.setattr("caelum.sidecar.validate_providers", validate)
    monkeypatch.setattr("caelum.credentials.store", store)
    result = await backend.dispatch(
        "setup.validate", {"consent": True, "keys": {"GROQ_API_KEY": "test-only"}}
    )
    assert captured == ["validated", "stored"]
    assert result == {"storage": {"GROQ_API_KEY": "file"}}


async def test_daemon_owner_loss_is_detected(monkeypatch):
    from caelum.service import owner_monitor

    monkeypatch.setattr("caelum.service.os.getppid", lambda: 1)
    with pytest.raises(RuntimeError, match="owner exited"):
        await owner_monitor(999)


@pytest.mark.parametrize(
    "params",
    [{"action": "delete"}, {"action": "start", "discard": "yes"}, {"action": "start", "extra": 1}],
)
def test_runtime_contract_rejects_invalid_controls(params):
    from caelum.ipc_contract import validate_request

    with pytest.raises(ValueError, match="parameters"):
        validate_request("control", params)


def test_typed_errors_do_not_expose_unexpected_exception_details():
    from caelum.ipc_contract import error_payload
    from caelum.providers import ProviderError

    assert error_payload(ProviderError("Rate limited", "rate_limit"))["retryable"]
    assert not error_payload(ProviderError("Invalid key", "invalid_key"))["retryable"]
    assert error_payload(KeyError("private-provider-body")) == {
        "code": "internal",
        "message": "Operation failed; check local permissions and desktop access",
        "retryable": False,
    }


async def test_live_sidecar_rejects_bad_payload_without_mutation(tmp_path):
    process = await asyncio.create_subprocess_exec(
        sys.executable,
        "-m",
        "caelum.sidecar",
        env={**os.environ, "CAELUM_CONFIG": str(tmp_path / "settings.toml")},
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    stdout, _ = await asyncio.wait_for(
        process.communicate(
            b'{"v":1,"id":1,"method":"control","params":{"action":"start","discard":"yes"}}\n'
        ),
        10,
    )
    reply = next(
        json.loads(line) for line in stdout.splitlines() if json.loads(line).get("id") == 1
    )
    assert reply["error_info"]["code"] == "invalid_request"
    assert not reply["error_info"]["retryable"]
    assert process.returncode == 0


def test_status_contract_accepts_real_feedback_and_extra_daemon_fields():
    from caelum.ipc_contract import STATUS, matches

    assert matches(
        STATUS,
        {
            "running": True,
            "state": "recording",
            "title": "Recording",
            "detail": "Release to stop",
            "paused": False,
            "error_kind": "",
            "metrics": [],
            "feedback": {
                "state": "recording",
                "elapsed_ms": 100,
                "history": [0, 0.1],
                "level": 0.1,
                "session_id": "example",
                "sequence": 2,
                "output": "DP-1",
                "error_code": "",
            },
        },
    )


async def test_empty_initial_daemon_feedback_is_omitted(backend, monkeypatch):
    from caelum.ipc_contract import STATUS, matches

    monkeypatch.setattr(
        "caelum.sidecar.request", lambda _: {"state": "hidden", "paused": False, "feedback": {}}
    )
    status = await backend.status()
    assert "feedback" not in status and matches(STATUS, status)


async def test_guarded_shutdown_rechecks_daemon_after_idle_snapshot(backend, monkeypatch):
    monkeypatch.setattr(
        backend, "status", AsyncMock(return_value={"running": True, "state": "hidden"})
    )
    calls = []

    def request(action):
        calls.append(action)
        raise RuntimeError("Finish dictation or discard pending audio before updating")

    monkeypatch.setattr("caelum.sidecar.request", request)
    stop = AsyncMock()
    monkeypatch.setattr(backend, "stop", stop)
    with pytest.raises(RuntimeError, match="Finish dictation"):
        await backend.dispatch("shutdown", {})
    assert calls == ["prepare-update"]
    stop.assert_not_awaited()


async def test_live_partial_settings_patch_preserves_existing_hidden_values(tmp_path):
    path = tmp_path / "settings.toml"
    config = Config()
    config.stt.vocabulary = "Caelum, example vocabulary"
    save(config, path)
    process = await asyncio.create_subprocess_exec(
        sys.executable,
        "-m",
        "caelum.sidecar",
        env={**os.environ, "CAELUM_CONFIG": str(path)},
        stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    stdout, _ = await asyncio.wait_for(
        process.communicate(
            b'{"v":1,"id":1,"method":"settings.save","params":{"config":{"desktop":{"color_theme":"ocean"}}}}\n'
        ),
        10,
    )
    reply = next(
        json.loads(line) for line in stdout.splitlines() if json.loads(line).get("id") == 1
    )
    assert reply["result"] == {"saved": True}
    assert load(path).desktop.color_theme == "ocean"
    assert load(path).stt.vocabulary == config.stt.vocabulary


async def test_bootstrap_exposes_credential_storage(backend, monkeypatch, tmp_path):
    from caelum import credentials

    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path))
    monkeypatch.setattr(credentials, "_secret", lambda *args: None)
    credentials.store("GROQ_API_KEY", "private-test-key")
    result = await backend.dispatch("bootstrap", {})
    assert result["credentials"]["GROQ_API_KEY"] == {
        "description": "key saved in private file (not encrypted)",
        "storage": "file",
    }
    assert "private-test-key" not in json.dumps(result)


async def test_interactive_practice_uses_release_signal_and_existing_insertion(backend, monkeypatch):
    from caelum.linux import Target

    config = load(backend.path)
    config.desktop.auto_copy = True
    save(config, backend.path)
    target = Target("0x123", 42, 0, "monitor")
    monkeypatch.setattr("caelum.sidecar.os.getppid", lambda: 42)
    monkeypatch.setattr(backend, "idle", AsyncMock())
    monkeypatch.setattr("caelum.portable.backend_name", lambda _: "hyprland")
    monkeypatch.setattr("caelum.linux.target_at_press", AsyncMock(return_value=target))
    inserted = AsyncMock(return_value=True)
    monkeypatch.setattr("caelum.linux.insert", inserted)
    monkeypatch.setattr("caelum.sidecar.practice", AsyncMock(return_value=("Real words", True)))
    started = asyncio.Event()
    loop = asyncio.get_running_loop()

    def capture(config, seconds, cancelled, level, finished):
        loop.call_soon_threadsafe(started.set)
        assert seconds == 15
        assert finished.wait(1)
        assert not cancelled.is_set()
        return b"test-pcm"

    monkeypatch.setattr("caelum.sidecar.record_sample", capture)
    task = asyncio.create_task(backend.dispatch("practice", {
        "consent": True, "interactive": True, "insert": True,
    }))
    await started.wait()
    await backend.dispatch("sample.cancel", {"finish": True})
    result = await task
    assert result == {"text": "Real words", "refined": True, "inserted": True}
    inserted.assert_awaited_once_with("Real words", target)
    assert "practice" in backend.setup_checks


async def test_update_channel_default_migration_persistence_and_invalid_patch(backend):
    assert Config().desktop.update_channel == "stable"
    backend.path.write_text("[desktop]\ncheck_updates = false\n")
    assert load(backend.path).desktop.update_channel == "stable"
    await backend.dispatch("settings.save", {"config": {"desktop": {"update_channel": "nightly"}}})
    config = load(backend.path)
    assert config.desktop.update_channel == "nightly" and not config.desktop.check_updates
    with pytest.raises(ValueError, match="Update channel"):
        await backend.dispatch("settings.save", {"config": {"desktop": {"update_channel": "dev"}}})
    assert load(backend.path) == config


async def test_channel_switch_invalidates_completed_and_inflight_update_checks(backend, monkeypatch):
    import threading

    from caelum import updates
    from caelum.ipc_contract import validate_request

    started = asyncio.Event()
    finish = threading.Event()
    loop = asyncio.get_running_loop()

    def slow_check(channel):
        assert channel == "nightly"
        loop.call_soon_threadsafe(started.set)
        assert finish.wait(5)
        return {"version": "0.6.0-rc.2"}

    async def select(channel):
        await backend.dispatch("settings.save", {"config": {"desktop": {"update_channel": channel}}})

    monkeypatch.setattr(backend, "idle", AsyncMock())
    await select("nightly")
    monkeypatch.setattr(updates, "check", lambda channel: {"version": "0.6.0-rc.1"})
    assert await backend.dispatch("updates.check", {}) == {"version": "0.6.0-rc.1"}
    with pytest.raises(ValueError, match="changed"):
        await backend.dispatch("updates.stage", {"version": "0.6.0-rc.2"})
    await select("stable")
    with pytest.raises(ValueError, match="Check for updates first"):
        await backend.dispatch("updates.stage", {})
    with pytest.raises(ValueError):
        validate_request("updates.stage", {"version": 3})
    await select("nightly")
    monkeypatch.setattr(updates, "check", slow_check)
    pending = asyncio.create_task(backend.dispatch("updates.check", {}))
    try:
        await asyncio.wait_for(started.wait(), 2)
        await select("stable")
        await select("nightly")
    finally:
        finish.set()
    assert await pending is None
    with pytest.raises(ValueError, match="Check for updates first"):
        await backend.dispatch("updates.stage", {})


async def test_dictionary_preview_matches_delivery_rules_without_writing(backend):
    config = load(backend.path)
    config.cleanup.replacements = {"sea lum studio": "Studio", "Caelum": "cascade"}
    save(config, backend.path)
    before = backend.path.read_bytes()
    result = await backend.dispatch("dictionary.preview", {
        "text": "SEA LUM studio, sea lum and sea lum_id.",
        "heard": "sea lum", "replacement": "Caelum",
    })
    assert result == {"text": "Studio, Caelum and sea lum_id.", "matches": 1}
    assert before == backend.path.read_bytes()
    with pytest.raises(ValueError, match="Dictionary"):
        await backend.dispatch("dictionary.preview", {"text": "x", "heard": " ", "replacement": "y"})


@pytest.mark.parametrize("method,params", [
    ("dictionary.preview", {"heard": "x", "replacement": 1, "text": "x"}),
    ("transcript.latest", {"history": True}),
])
def test_invalid_correction_requests(method, params):
    from caelum.ipc_contract import validate_request

    with pytest.raises(ValueError, match="Invalid request"):
        validate_request(method, params)
