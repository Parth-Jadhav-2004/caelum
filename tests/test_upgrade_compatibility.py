"""Load actual release-era formats; never use a developer's configuration/history."""

import os
import shutil
import sqlite3
from pathlib import Path

import pytest
from caelum.config import load, save
from caelum.history import History
from caelum.sidecar import Backend

FIXTURES = Path(__file__).with_name("fixtures") / "upgrades"


def copy_legacy_settings(release, tmp_path):
    path = tmp_path / "config.toml"
    shutil.copyfile(FIXTURES / release / "settings.toml", path)
    if os.name != "nt":
        # Reproduce an owner-controlled legacy file even in group-writable checkouts.
        path.chmod(0o644)
    return path


@pytest.mark.parametrize("release", ["v0.3.9", "v0.4.0"])
async def test_release_upgrade_preserves_config_history_and_lifetime_totals(tmp_path, release):
    root = FIXTURES / release
    config = copy_legacy_settings(release, tmp_path)
    database = tmp_path / "history.sqlite3"
    with sqlite3.connect(database) as connection:
        connection.executescript((root / "history.sql").read_text())
        original = connection.execute("SELECT * FROM dictations").fetchall()
        schema = connection.execute("PRAGMA table_info(dictations)").fetchall()
    before = config.read_bytes()
    settings = load(config)
    assert config.read_bytes() == before
    if os.name != "nt":
        assert config.stat().st_mode & 0o777 == 0o600
    assert settings.desktop.color_theme == "caelum"
    backend = Backend(config)
    backend.history = History(config, database)
    bootstrap = await backend.dispatch("bootstrap", {})
    assert bootstrap["config"]["app"]["hotkey"] == settings.app.hotkey
    assert (await backend.dispatch("history", {}))[0][
        "final_transcript"
    ] == "Example historical dictation"
    assert (await backend.dispatch("summary", {}))["total_words"] == 3
    await backend.dispatch("settings.save", {"config": {"desktop": {"color_theme": "ocean"}}})
    assert load(config).stt == settings.stt
    assert load(config).app == settings.app
    with sqlite3.connect(database) as connection:
        rows = connection.execute("SELECT * FROM dictations").fetchall()
        assert [row[:-2] for row in rows] == original
        assert all(row[-2:] == ("online", "auto") for row in rows)
        assert connection.execute("PRAGMA table_info(dictations)").fetchall()[:-2] == schema
        assert connection.execute("PRAGMA integrity_check").fetchone()[0] == "ok"


@pytest.mark.parametrize("release", ["v0.3.9", "v0.4.0"])
def test_failed_upgrade_settings_write_keeps_old_file(tmp_path, monkeypatch, release):
    path = copy_legacy_settings(release, tmp_path)
    previous = path.read_bytes()
    settings = load(path)
    settings.desktop.color_theme = "iris"

    def interrupted(*args, **kwargs):
        raise OSError("simulated power loss before atomic rename")

    monkeypatch.setattr("caelum.config.os.replace", interrupted)
    with pytest.raises(OSError):
        save(settings, path)
    assert path.read_bytes() == previous
    assert not list(tmp_path.glob(".caelum-*"))
