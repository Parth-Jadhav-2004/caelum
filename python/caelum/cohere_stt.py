"""Local Cohere Transcribe 2 inference using catalog-verified GGUF weights."""

from .audio import RATE
from .providers import ProviderError


class CohereV2:
    def __init__(self, model, path, threads, language, *, device):
        from transcribe_cpp import Model, TranscribeError, backend_available

        if device == "gpu" and not backend_available("vulkan"):
            raise ProviderError(
                "Cohere Transcribe 2 needs a Vulkan-capable GPU and driver for GPU mode. "
                "Choose Auto or CPU.", "local_setup",
            )
        backend = "vulkan" if device == "gpu" else device
        weights = next(path / item["path"] for item in model["files"] if item["role"] == "model")
        self.language = language or None
        try:
            self.model = Model(weights, backend=backend)
        except TranscribeError:
            if backend != "auto":
                raise
            self.model = Model(weights, backend="cpu")
        try:
            self.device = self.model.device.kind
            self.session = self.model.session(n_threads=threads)
        except Exception:
            self.model.close()
            raise

    def transcribe(self, samples):
        # The feature extractor needs at least two 10 ms frames.
        if len(samples) < RATE // 50:
            return "", [], []
        result = self.session.run(samples, language=self.language, timestamps="word",
                                  transcript_style="verbatim")
        self.detected_language = result.language
        words = []
        duration_ms = len(samples) * 1000 / RATE
        for word in result.words:
            if word.text.strip() and 0 <= word.t0_ms <= word.t1_ms and word.t0_ms < duration_ms:
                words.append({"word": word.text.strip(), "start": word.t0_ms / 1000,
                              "end": min(word.t1_ms, duration_ms) / 1000})
        return result.text, words, [token.id for token in result.tokens]

    def close(self):
        # Closing the model also closes its sessions.
        self.model.close()
