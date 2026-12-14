from dataclasses import replace
from unittest.mock import AsyncMock

import pytest
from caelum.config import Config, load, save
from caelum.hardware import Hardware
from caelum.ipc_contract import METHODS, matches
from caelum.models import ModelManager
from caelum.sidecar import Backend


def test_model_list_contract_hardware_gate_and_extra(tmp_path, monkeypatch):
    monkeypatch.setattr("caelum.models.importlib.util.find_spec", lambda _: None)
    manager = ModelManager(tmp_path)
    hardware = Hardware(mem_total_mb=4096, mem_available_mb=2000, cores=2, arch="x86_64",
                        avx2=True, disk_free_mb=10000)
    result = {**manager.list(Config(), hardware), "pending_use": None}
    assert matches(METHODS["models.list"]["result"], result)
    cohere = next(m for m in result["models"] if m["id"] == "cohere-transcribe")
    assert cohere["visible"] is False
    assert cohere["disabled_reason"] == "Needs 8 GB memory"
    whisper = next(m for m in result["models"] if m["id"] == "whisper-turbo")
    assert whisper["disabled_reason"] == "Needs an extra component."
    assert manager.list(Config(), replace(hardware, mem_total_mb=16384))["recommended"]["id"] == "parakeet-110m"


def test_cohere_v2_variants_require_the_packaged_runtime_and_list_separately(tmp_path, monkeypatch):
    modules = {"sherpa_onnx", "transcribe_cpp"}
    monkeypatch.setattr("caelum.models.importlib.util.find_spec",
                        lambda name: object() if name in modules else None)
    manager = ModelManager(tmp_path)
    hardware = Hardware(mem_total_mb=4096, arch="x86_64", avx2=True, disk_free_mb=10000)

    def entries():
        result = manager.list(Config(), hardware)
        return {model["id"]: model for model in result["models"]}

    nano = "cohere-transcribe-2.0-nano"
    full = "cohere-transcribe-2.0"
    assert entries()[nano]["disabled_reason"] == "Needs an extra component."
    assert entries()[full]["disabled_reason"] == "Needs 8 GB memory"
    modules.add("transcribe_cpp_native")
    assert entries()[nano]["visible"] and entries()[nano]["disabled_reason"] is None
    hardware.mem_total_mb = 8192
    models = entries()
    assert models[full]["visible"] and models[full]["disabled_reason"] is None
    assert models[full]["download_bytes"] > models[nano]["download_bytes"]
    assert all(models[model]["auto_language"] and len(models[model]["languages"]) == 14
               for model in (nano, full))


async def test_fresh_bootstrap_and_language_recommendations_leave_model_directory_empty(tmp_path, monkeypatch):
    path = tmp_path / "config.toml"
    save(Config(), path)
    backend = Backend(path)
    monkeypatch.setattr("caelum.sidecar.credentials.describe", lambda _: "Not set")
    await backend.dispatch("bootstrap", {})
    for language in ("en", "hi", "ja"):
        result = await backend.dispatch("models.list", {"language": language})
        assert result["models"] and all(m["state"] == "not_installed" for m in result["models"])
        assert result["pending_use"] is None
    assert not backend.models.states and not backend.models.queue
    assert not (backend.models.root / ".download").exists()


async def test_models_use_requires_successful_load_and_refuses_busy(tmp_path, monkeypatch):
    path = tmp_path / "config.toml"
    save(Config(), path)
    backend = Backend(path)
    monkeypatch.setattr(backend, "status", AsyncMock(return_value={
        "running": False, "state": "hidden",
    }))
    before = path.read_bytes()
    from caelum.providers import ProviderError, Providers

    with pytest.raises(ProviderError, match="not downloaded"):
        await backend.dispatch("models.use", {"id": "parakeet-110m"})
    assert path.read_bytes() == before
    candidate = AsyncMock()
    monkeypatch.setattr(Providers, "prepare_local", AsyncMock(return_value=candidate))
    result = await backend.dispatch("models.use", {"id": "parakeet-110m"})
    assert result == {"saved": True}
    config = load(path)
    assert config.stt.engine == "local"
    assert config.stt.local_model == "parakeet-110m"
    monkeypatch.setattr(backend, "status", AsyncMock(return_value={
        "running": True, "state": "recording",
    }))
    before = path.read_bytes()
    with pytest.raises(RuntimeError, match="Finish"):
        await backend.dispatch("models.use", {"id": "parakeet-v3"})
    assert path.read_bytes() == before


async def test_remove_in_use_and_fallback_model_is_blocked(tmp_path):
    path = tmp_path / "config.toml"
    config = Config()
    config.stt.engine, config.stt.local_model = "local", "parakeet-v3"
    save(config, path)
    backend = Backend(path)
    with pytest.raises(RuntimeError, match="Switch to another model first"):
        await backend.dispatch("models.remove", {"id": "parakeet-v3"})
    config.stt.engine, config.stt.fallback = "online", "local"
    save(config, path)
    with pytest.raises(RuntimeError, match="Switch to another model first"):
        await backend.dispatch("models.remove", {"id": "parakeet-v3"})


async def test_skip_practice_finishes_with_download_still_queued(tmp_path, monkeypatch):
    from caelum.onboarding import Progress

    path = tmp_path / "config.toml"
    config = Config()
    config.stt.engine, config.stt.local_model = "local", "parakeet-v3"
    save(config, path)
    backend = Backend(path)
    backend.setup_checks = {"microphone", "shortcut"}
    backend.models.states["parakeet-v3"] = {"state": "downloading"}
    monkeypatch.setattr(backend, "start", AsyncMock())
    await backend.dispatch("setup.finish", {"skip_practice": True})
    assert Progress.load(path).complete
    assert backend.models.states["parakeet-v3"]["state"] == "downloading"


async def test_first_local_setup_preserves_pending_download(tmp_path, monkeypatch):
    path = tmp_path / "config.toml"
    save(Config(), path)
    backend = Backend(path)
    backend.pending_model = "parakeet-v3"
    monkeypatch.setattr(backend, "status", AsyncMock(return_value={"running": False, "state": "hidden"}))
    await backend.dispatch("settings.save", {"config": {"stt": {"engine": "local"}}})
    assert backend.pending_model == "parakeet-v3"
    assert load(path).stt.local_model == ""


async def test_pending_selection_survives_failure_without_retry_loop(tmp_path, monkeypatch):
    path = tmp_path / "config.toml"
    save(Config(), path)
    backend = Backend(path)
    backend.pending_model = "cohere-transcribe"
    backend.model_failures["cohere-transcribe"] = "Not enough memory"
    monkeypatch.setattr("caelum.sidecar.installed", lambda _: True)
    monkeypatch.setattr(backend, "use_model", AsyncMock())
    await backend.apply_pending()
    backend.use_model.assert_not_called()
    assert backend.pending_model == "cohere-transcribe"
