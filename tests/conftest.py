"""Never read a developer's real credentials or history during unit tests."""

import os

import pytest


@pytest.fixture(autouse=True)
def isolated_xdg(tmp_path, monkeypatch, request):
    if os.name == "nt":
        monkeypatch.setenv("APPDATA", str(tmp_path / "roaming"))
        monkeypatch.setenv("LOCALAPPDATA", str(tmp_path / "local"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "xdg-config"))
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "xdg-data"))
    if os.environ.get("CAELUM_NATIVE_TESTS") == "1" and request.node.path.name == "test_native.py":
        # Session integration must use the real compositor socket while config,
        # credentials and history remain isolated. Ordinary tests stay hermetic.
        if not os.environ.get("XDG_RUNTIME_DIR"):
            pytest.skip("No active desktop runtime is available")
        return
    runtime = tmp_path / "runtime"
    runtime.mkdir(mode=0o700)
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(runtime))


@pytest.fixture
def deliver_correction():
    """Exercise production cleanup and delivery with synthetic recognized text."""
    from unittest.mock import AsyncMock

    from caelum.config import Config
    from caelum.orchestrator import Orchestrator
    from caelum.providers import Providers, Transcript

    async def deliver(heard, target, bindings, *, auto_copy=False, engine="online"):
        config = Config()
        config.stt.engine = engine
        config.cleanup.model = ""
        config.desktop.auto_copy = auto_copy
        config.cleanup.replacements = {"update the Redmi": "update the README"}
        provider = Providers(config, client=AsyncMock())
        provider.stt = AsyncMock(return_value=Transcript(heard, []))
        core = Orchestrator(config, provider, AsyncMock(), bindings)
        core.target = target
        core.pcm = bytes(320)
        return await core.deliver(await core.finished_transcript())

    return deliver
