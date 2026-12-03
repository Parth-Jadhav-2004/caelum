"""Protect the authenticated rustup bootstrap boundary without network access."""

import hashlib
import importlib
import io
import sys
from pathlib import Path
from unittest.mock import Mock

import pytest


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
bootstrap = importlib.import_module("rustup_bootstrap")


def test_bootstrap_identity_pins_versioned_archive():
    assert bootstrap.identity() == {
        "version": "1.29.0",
        "target": "x86_64-unknown-linux-gnu",
        "sha256": "4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10",
    }
    assert bootstrap.URL == (
        "https://static.rust-lang.org/rustup/archive/1.29.0/"
        "x86_64-unknown-linux-gnu/rustup-init"
    )


def test_modified_bootstrap_is_never_executed(monkeypatch):
    execute = Mock()
    monkeypatch.setattr(bootstrap, "urlopen", lambda *args, **kwargs: io.BytesIO(b"modified"))
    monkeypatch.setattr(bootstrap.subprocess, "run", execute)
    monkeypatch.setattr(bootstrap.platform, "system", lambda: "Linux")
    monkeypatch.setattr(bootstrap.platform, "machine", lambda: "x86_64")

    with pytest.raises(ValueError, match="reviewed SHA-256"):
        bootstrap.install()

    execute.assert_not_called()


def test_verified_bootstrap_preserves_minimal_install(monkeypatch):
    artifact = b"reviewed rustup-init"
    observed = {}

    def execute(command, *, check, env):
        observed["artifact"] = Path(command[0]).read_bytes()
        observed["arguments"] = command[1:]
        observed["check"] = check
        observed["skip_path_check"] = env["RUSTUP_INIT_SKIP_PATH_CHECK"]

    monkeypatch.setattr(bootstrap, "SHA256", hashlib.sha256(artifact).hexdigest())
    monkeypatch.setattr(bootstrap, "urlopen", lambda *args, **kwargs: io.BytesIO(artifact))
    monkeypatch.setattr(bootstrap.subprocess, "run", execute)
    monkeypatch.setattr(bootstrap.platform, "system", lambda: "Linux")
    monkeypatch.setattr(bootstrap.platform, "machine", lambda: "x86_64")

    bootstrap.install()

    assert observed == {
        "artifact": artifact,
        "arguments": ["-y", "--profile", "minimal", "--default-toolchain", "none"],
        "check": True,
        "skip_path_check": "yes",
    }
