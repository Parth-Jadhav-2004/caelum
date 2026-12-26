"""Never read a developer's real credentials or history during unit tests."""

import os
import subprocess

import pytest


@pytest.fixture(scope="session")
def signing_keys():
    """Share only immutable key bytes. Each test owns its files and trust policy."""

    def generate():
        private = subprocess.check_output(["openssl", "genpkey", "-algorithm", "ED25519"])
        public = subprocess.check_output(["openssl", "pkey", "-pubout"], input=private)
        return private, public

    return generate(), generate()


@pytest.fixture(scope="session", autouse=True)
def owner_controlled_fixtures():
    """Keep temporary settings writable only by their owner, even under umask 002."""
    if os.name == "nt":
        yield
        return
    previous = os.umask(0o077)
    try:
        os.umask(previous | 0o022)
        yield
    finally:
        os.umask(previous)


@pytest.fixture(autouse=True)
def isolated_xdg(tmp_path, monkeypatch):
    if os.name == "nt":
        monkeypatch.setenv("APPDATA", str(tmp_path / "roaming"))
        monkeypatch.setenv("LOCALAPPDATA", str(tmp_path / "local"))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path / "xdg-config"))
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "xdg-data"))
    runtime = tmp_path / "runtime"
    runtime.mkdir(mode=0o700)
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(runtime))
