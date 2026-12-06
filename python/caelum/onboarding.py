"""Resumable setup and explicitly consented, bounded practice recording."""

import asyncio
import hashlib
import json
import os
import time
from copy import deepcopy
from dataclasses import asdict, dataclass, field
from pathlib import Path

from .audio import Capture
from .config import _atomic_write_private, _read_private_file, validate
from .portable import backend_name
from .providers import ProviderError, Providers

PRIVACY = (
    "In Online mode, speech and custom vocabulary are sent to your transcription provider. Local mode transcribes "
    "on this computer and uses offline cleanup. In Online mode, when refinement is on, text is sent "
    "to your refinement provider. Regular dictations save final text in local history when "
    "Save dictation history is on (disable it in Settings → Privacy & data) "
    "and copy the finished transcript to your clipboard. After consent, practice records up to 15 seconds. On Hyprland, "
    "the result is inserted into the setup box through the clipboard; clipboard managers may keep it. "
    "Elsewhere, the result is only shown in setup. "
    "History is not encrypted by Caelum. Exports and clipboard managers keep independent copies. "
    "Groq free usage has provider limits."
)


def privacy(config):
    if config.stt.engine != "local":
        return PRIVACY
    prefix = (
        "Online fallback is enabled. If the model can't run, that dictation is sent "
        "to your online provider. If Online text cleanup is enabled, the text is sent "
        "to your cleanup provider."
        if config.stt.fallback == "online" else
        "Audio stays on this computer. Caelum downloads speech models once from Hugging Face "
        "or GitHub."
    )
    return prefix + " Regular dictations" + PRIVACY.split("Regular dictations", 1)[1]


def setup_fingerprint(config, *, legacy_reduced_motion=None):
    app = asdict(config.app)
    if legacy_reduced_motion is not None:
        app["reduced_motion"] = legacy_reduced_motion
    cleanup = asdict(config.cleanup)
    # A delivery preference does not invalidate provider or microphone checks.
    cleanup.pop("online_replacements")
    return hashlib.sha256(json.dumps({
        "app": app, "stt": asdict(config.stt), "cleanup": cleanup,
    }, sort_keys=True).encode()).hexdigest()


@dataclass
class Progress:
    stage: int = 0
    complete: bool = False
    checks: list = field(default_factory=list)
    fingerprint: str = ""

    def matches_settings(self, config):
        # RC1 and earlier hashed the motion switch along with the settings being checked.
        return bool(self.fingerprint) and any(
            self.fingerprint == setup_fingerprint(config, legacy_reduced_motion=value)
            for value in (None, False, True)
        )

    @classmethod
    def load(cls, config_path):
        path = Path(config_path).with_name("onboarding.json")
        try:
            data = json.loads(
                _read_private_file(path, "Onboarding", repair_read_only=True).decode("utf-8")
            )
            return cls(max(0, min(4, int(data["stage"]))), data["complete"] is True,
                       [value for value in data.get("checks", []) if value in {
                           "provider", "microphone", "shortcut", "practice"
                       }], str(data.get("fingerprint", "")))
        except FileNotFoundError:
            return cls()
        except (UnicodeDecodeError, ValueError, KeyError, TypeError):
            return cls()

    def save(self, config_path):
        path = Path(config_path).with_name("onboarding.json")
        _atomic_write_private(
            path,
            json.dumps(asdict(self)).encode("utf-8"),
            "Onboarding",
            repair_read_only=True,
        )


async def validate_providers(config, credential_resolver=None):
    validate(config)
    provider = Providers(config, credential_resolver=credential_resolver)
    try:
        for title, settings in (("Transcription", config.stt), ("Refinement", config.cleanup)):
            if title == "Transcription" and config.stt.engine == "local":
                await provider.models(settings)
                continue
            if title == "Refinement" and config.stt.engine == "local":
                continue
            if not settings.model:
                if title == "Transcription":
                    raise ValueError("Choose a transcription model")
                continue
            if settings.model not in await provider.models(settings):
                raise ProviderError(f"{title} model unavailable; choose another model", "model")
    finally:
        await provider.aclose()


async def check_shortcut(config):
    validate(config)
    if os.name == "nt":
        from .windows_desktop import check_shortcut as windows_check

        return {"state": "available", "message": windows_check(config.app.hotkey)}
    if backend_name(config) == "hyprland":
        from .linux import hypr_json, shortcut_keys

        if (await hypr_json("status")).get("configProvider") != "lua":
            raise RuntimeError("This Hyprland session needs Lua integration; use portable mode")
        starts, _ = shortcut_keys(config.app.hotkey)
        binds = await hypr_json("binds")
        if any(
            item["key"].upper() == key.upper()
            and item["modmask"] == mask
            and not item.get("description", "").startswith("Caelum")
            for _, key, mask in starts
            for item in binds
        ):
            raise RuntimeError("Shortcut is already in use. Choose another shortcut")
        return {"state": "available", "message": "Shortcut is available on Hyprland."}
    from .portable import portal_trigger

    if portal_trigger(config.app.hotkey) is None:
        return {"state": "manual", "message": (
            "Shortcut inactive: this desktop requires a non-modifier key. "
            "Choose another shortcut or continue with Record / Finish recording."
        )}
    return {"state": "pending", "message": (
        "Your desktop may ask permission when the service starts. Until it registers "
        "the shortcut, use Record / Finish recording."
    )}


def record_sample(config, seconds, cancelled, level=lambda value: None, finished=None):
    capture = Capture(config.app)
    try:
        capture.start()
        end = time.monotonic() + seconds
        while time.monotonic() < end and not (finished and finished.is_set()):
            if cancelled.is_set():
                raise RuntimeError("Recording cancelled; sample discarded")
            if capture.error:
                raise RuntimeError(str(capture.error))
            level(capture.level)
            time.sleep(0.04)
        if cancelled.is_set():
            raise RuntimeError("Recording cancelled; sample discarded")
        capture.stop()
        if capture.error:
            raise RuntimeError(str(capture.error))
        return capture.snapshot() if capture.speech_ms >= 80 else b""
    finally:
        try:
            capture.stop()
        finally:
            capture.discard()
            level(0)


async def practice(config, pcm, cancelled):
    if config.stt.engine == "local":
        config = deepcopy(config)
        config.stt.fallback = "none"  # Practice's explicit promise: stays on this computer.
    provider = Providers(config)

    async def transcribe():
        raw = (await provider.stt(pcm)).text
        if not raw:
            raise RuntimeError("No speech detected. Try the practice recording again")
        text, refined = await provider.cleanup(raw)
        if not text:
            raise RuntimeError("Cleanup removed all the dictated text. Try another phrase.")
        return text, refined

    task = asyncio.create_task(transcribe())
    try:
        while not task.done():
            if cancelled.is_set():
                raise RuntimeError("Practice cancelled; sample discarded")
            await asyncio.sleep(0.05)
        return await task
    finally:
        task.cancel()
        await asyncio.gather(task, return_exceptions=True)
        await provider.aclose()
