import sys
from types import SimpleNamespace
from unittest.mock import Mock

import numpy as np
import pytest
from caelum.audio import RATE
from caelum.hardware import Hardware
from caelum.local_stt import LocalEngine, runtime_adapter
from caelum.models import get_model
from caelum.providers import ProviderError


class NativeError(Exception):
    pass


@pytest.fixture
def native(monkeypatch):
    runtime = SimpleNamespace(
        Model=Mock(), TranscribeError=NativeError, backend_available=Mock(return_value=True),
    )
    runtime.Model.return_value.device.kind = "cpu"
    monkeypatch.setitem(sys.modules, "transcribe_cpp", runtime)
    return runtime


@pytest.mark.parametrize(("model_id", "language"), [
    ("cohere-transcribe-2.0-nano", ""), ("cohere-transcribe-2.0", "fr"),
])
async def test_verified_model_decodes_in_memory_and_closes_on_unload(
    tmp_path, monkeypatch, native, model_id, language,
):
    verified = Mock(return_value=True)
    monkeypatch.setattr("caelum.local_stt.installed", verified)
    monkeypatch.setattr("caelum.hardware.detect", lambda **_: Hardware(
        arch="x86_64", avx2=True, mem_total_mb=16384, mem_available_mb=8192,
    ))
    native_model = native.Model.return_value
    session = native_model.session.return_value
    session.run.return_value = SimpleNamespace(
        text="Bonjour", language=language, tokens=[SimpleNamespace(id=42)],
        words=[SimpleNamespace(text=" Bonjour", t0_ms=100, t1_ms=400)],
    )
    engine = LocalEngine(root=tmp_path, threads=2, language=language, device="cpu",
                         vocabulary="Never send this", speech_detector=lambda _: [(0, RATE)])
    try:
        await engine.load(model_id)
        verified.assert_called_once_with(model_id, tmp_path, full=True)
        path = tmp_path / model_id / get_model(model_id)["files"][0]["path"]
        native.Model.assert_called_once_with(path, backend="cpu")
        native_model.session.assert_called_once_with(n_threads=2)
        assert engine.active_device == "cpu"
        result = await engine.transcribe(np.full(RATE, 2000, dtype="<i2").tobytes(), start=RATE)
        assert result.text == "Bonjour"
        assert result.language == (language or "auto")
        assert result.words == [{"word": "Bonjour", "start": 1.1, "end": 1.4}]
        assert session.run.call_args.kwargs == {
            "language": language or None, "timestamps": "word", "transcript_style": "verbatim",
        }
        samples, = session.run.call_args.args
        assert samples.dtype == np.float32 and len(samples) == RATE
    finally:
        await engine.aclose()
    native_model.close.assert_called_once_with()


def test_gpu_policy_and_auto_retry(tmp_path, native):
    model = get_model("cohere-transcribe-2.0-nano")
    args = model, tmp_path, 4, "", ""
    native.backend_available.return_value = False
    with pytest.raises(ProviderError, match="Vulkan-capable GPU"):
        runtime_adapter(*args, device="gpu")
    native.backend_available.assert_called_once_with("vulkan")
    native.Model.assert_not_called()

    native.backend_available.return_value = True
    native_model = native.Model.return_value
    native_model.device.kind = "vulkan"
    assert runtime_adapter(*args, device="gpu").device == "vulkan"
    assert native.Model.call_args.kwargs == {"backend": "vulkan"}

    native_model.device.kind = "cpu"
    native.Model.reset_mock()
    native.Model.side_effect = [NativeError("allocation failed"), native_model]
    assert runtime_adapter(*args).device == "cpu"
    assert [call.kwargs["backend"] for call in native.Model.call_args_list] == ["auto", "cpu"]


def test_short_audio_is_not_sent_to_the_runtime(tmp_path, native):
    model = get_model("cohere-transcribe-2.0-nano")
    adapter = runtime_adapter(model, tmp_path, 2, "", "", device="cpu")
    assert adapter.transcribe(np.full(RATE // 50 - 1, 0.3, dtype=np.float32)) == ("", [], [])
    native.Model.return_value.session.return_value.run.assert_not_called()
