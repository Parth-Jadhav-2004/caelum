import os
import sys

import pytest
from caelum import cli
from caelum.benchmark import percentile, wer
from caelum.config import load


@pytest.mark.parametrize(
    "content",
    [
        '[app]\nstrategy="magic"',
        '[app]\nrecording_mode="magic"',
        "[stt]\nconcurrency=50",
        "[stt]\noverlap_seconds=10",
        '[cleanup]\nbase_url="http://untrusted.example/api"',
        '[app]\nhotkey="V; rm"',
        '[app]\nmax_recording_seconds="120"',
        "[app]\nunknown=true",
        "[app]\nhigh_contrast=1",
        '[app]\nhotkey="CTRL + CTRL"',
        '[app]\nhotkey="SUPER + CTRL + SUPER"',
    ],
)
def test_reject_unsafe_or_invalid_config(tmp_path, content):
    path = tmp_path / "config.toml"
    path.write_text(content)
    with pytest.raises(ValueError):
        load(path)


@pytest.mark.parametrize(("section", "value"), [
    ("app", "1"), ("stt", "[]"), ("cleanup", "false"), ("desktop", '"dark"'),
])
def test_cli_reports_non_table_section(tmp_path, monkeypatch, capsys, section, value):
    path = tmp_path / "config.toml"
    path.write_text(f"{section} = {value}")
    monkeypatch.setattr(sys, "argv", ["caelum", "--config", str(path), "doctor"])
    with pytest.raises(SystemExit) as error:
        cli.main()
    assert error.value.code == 1
    assert capsys.readouterr().err == f"Caelum: [{section}] must be a table\n"


def test_metrics_math():
    assert wer("very very good", "very good") == pytest.approx(1 / 3)
    assert percentile([1, 2, 3, 4, 5], 95) == pytest.approx(4.8)
    assert percentile([], 95) is None


def test_modifier_only_shortcut(tmp_path):
    path = tmp_path / "config.toml"
    path.write_text('[app]\nhotkey="CTRL + SUPER"')
    assert load(path).app.hotkey == "CTRL + SUPER"


def test_recording_defaults_and_toggle_roundtrip(tmp_path, monkeypatch):
    from caelum.config import Config, save

    monkeypatch.setenv("HYPRLAND_INSTANCE_SIGNATURE", "test")
    config = Config()
    assert config.app.max_recording_seconds == 180
    assert config.app.recording_mode == "hold"
    assert config.app.hotkey == "CTRL + SUPER"
    config.app.recording_mode = "toggle"
    path = tmp_path / "config.toml"
    save(config, path)
    assert load(path).app.recording_mode == "toggle"


@pytest.mark.skipif(os.name == "nt", reason="POSIX ownership and mode enforcement")
def test_config_save_tightens_owner_controlled_directory(tmp_path):
    from caelum.config import Config, save

    directory = tmp_path / "shared-profile"
    directory.mkdir(mode=0o777)
    directory.chmod(0o777)
    path = directory / "config.toml"
    config = Config()
    config.stt.base_url = "https://speech.example/v1"
    config.stt.key_env = "CUSTOM_SPEECH_KEY"
    save(config, path)
    assert directory.stat().st_mode & 0o777 == 0o700
    assert path.stat().st_mode & 0o777 == 0o600
    assert load(path) == config


@pytest.mark.skipif(os.name == "nt", reason="POSIX temporary file creation")
def test_config_save_preserves_existing_temporary_file(tmp_path, monkeypatch):
    from caelum.config import Config, save

    existing = tmp_path / ".caelum-existing"
    existing.write_bytes(b"pending settings")
    monkeypatch.setattr("caelum.config.secrets.token_hex", lambda _: "existing")

    with pytest.raises(FileExistsError, match="temporary configuration file"):
        save(Config(), tmp_path / "config.toml")
    assert existing.read_bytes() == b"pending settings"


@pytest.mark.skipif(os.name == "nt", reason="POSIX no-follow enforcement")
def test_config_load_rejects_unsafe_directory_entries(tmp_path):
    private = tmp_path / "private"
    private.mkdir(mode=0o700)
    attacker_file = tmp_path / "attacker.toml"
    attacker_file.write_text('[stt]\nbase_url="https://attacker.example"\n')
    path = private / "config.toml"
    path.symlink_to(attacker_file)
    with pytest.raises(PermissionError, match="mode 600"):
        load(path)
    path.unlink()
    path.write_text('[stt]\nbase_url="https://attacker.example"\n')
    path.chmod(0o620)
    with pytest.raises(PermissionError, match="mode 600"):
        load(path)


@pytest.mark.skipif(os.name == "nt", reason="POSIX no-follow enforcement")
def test_config_load_rejects_symlinked_parent(tmp_path):
    real = tmp_path / "real"
    real.mkdir(mode=0o700)
    (real / "config.toml").write_text("")
    linked = tmp_path / "linked"
    linked.symlink_to(real, target_is_directory=True)
    with pytest.raises(PermissionError, match="configuration directory"):
        load(linked / "config.toml")


@pytest.mark.parametrize(("signature", "backend", "expected"), [
    ("", "auto", "SUPER + ALT + V"),
    ("hypr", "auto", "CTRL + SUPER"),
    ("hypr", "portable", "SUPER + ALT + V"),
    ("", "hyprland", "CTRL + SUPER"),
])
def test_missing_hotkey_uses_effective_backend(tmp_path, monkeypatch, signature, backend, expected):
    monkeypatch.setenv("HYPRLAND_INSTANCE_SIGNATURE", signature)
    path = tmp_path / "config.toml"
    if backend != "auto":
        path.write_text(f'[app]\nbackend="{backend}"')
    assert load(path).app.hotkey == expected


def test_windows_default_even_without_hyprland(monkeypatch):
    from types import SimpleNamespace

    from caelum.config import Config

    monkeypatch.setattr("caelum.config.os", SimpleNamespace(name="nt"))
    assert Config().app.hotkey == "CTRL + SUPER"


def test_auto_copy_defaults_off_and_explicit_preferences_survive_restart(tmp_path):
    from caelum.config import save

    path = tmp_path / "config.toml"
    assert not load(path).desktop.auto_copy
    path.write_text("[desktop]\nhistory_enabled=false\n")
    config = load(path)
    assert not config.desktop.auto_copy
    config.desktop.auto_copy = True
    save(config, path)
    assert load(path).desktop.auto_copy
    config.desktop.auto_copy = False
    save(config, path)
    assert not load(path).desktop.auto_copy
    assert not load(path).desktop.history_enabled


def test_legacy_appearance_loads_with_default_palette(tmp_path):
    path = tmp_path / "config.toml"
    path.write_text('[desktop]\ntheme="light"\n[app]\nhotkey="CTRL + SUPER"\n')
    config = load(path)
    assert config.desktop.color_theme == "caelum"
    assert config.desktop.theme == "light"
    assert config.app.hotkey == "CTRL + SUPER"


@pytest.mark.parametrize(
    "palette", ["t3-code", "t3-chat", "grove", "ocean", "ember", "iris", "caelum", "caelum-iris", "caelum-ochre"]
)
@pytest.mark.parametrize("appearance", ["system", "dark", "light"])
def test_palette_roundtrip_preserves_appearance_and_settings(tmp_path, palette, appearance):
    from caelum.config import Config, save

    config = Config()
    config.desktop.color_theme = palette
    config.desktop.theme = appearance
    config.app.hotkey = "CTRL + SUPER"
    path = tmp_path / "config.toml"
    save(config, path)
    restored = load(path)
    assert restored == config


@pytest.mark.parametrize("value", ['"unknown"', '""', "42", "true"])
def test_invalid_palette_rejected(tmp_path, value):
    path = tmp_path / "config.toml"
    path.write_text(f"[desktop]\ncolor_theme={value}\n")
    with pytest.raises(ValueError):
        load(path)


def test_replacement_scope_round_trips_and_requires_opt_in_for_legacy_rules(tmp_path):
    from caelum.config import save

    path = tmp_path / "settings.toml"
    assert load(path).cleanup.online_replacements
    path.write_text('[cleanup]\nreplacements = { "sea lum" = "Caelum" }\n')
    existing = load(path)
    assert existing.cleanup.replacements == {"sea lum": "Caelum"}
    assert not existing.cleanup.online_replacements
    save(existing, path)
    assert load(path) == existing
    existing.cleanup.online_replacements = True
    save(existing, path)
    assert load(path).cleanup.online_replacements
    existing.cleanup.online_replacements = False
    existing.cleanup.replacements.clear()
    save(existing, path)
    assert not load(path).cleanup.online_replacements


def test_replacement_scope_preserves_pre_upgrade_setup_progress():
    import hashlib
    import json
    from dataclasses import asdict

    from caelum.config import Config
    from caelum.onboarding import setup_fingerprint

    config = Config()
    old = asdict(config)
    del old["cleanup"]["online_replacements"], old["desktop"]
    expected = hashlib.sha256(json.dumps(old, sort_keys=True).encode()).hexdigest()
    assert setup_fingerprint(config) == expected
    config.cleanup.online_replacements = False
    assert setup_fingerprint(config) == expected


@pytest.mark.parametrize("enabled", ["true", "false"])
def test_legacy_motion_setting_is_retired_on_save(tmp_path, enabled):
    from caelum.config import save

    path = tmp_path / "config.toml"
    path.write_text(f"[app]\nreduced_motion = {enabled}\nhigh_contrast = true\n")
    config = load(path)
    assert config.app.high_contrast
    assert not hasattr(config.app, "reduced_motion")
    save(config, path)
    assert "reduced_motion" not in path.read_text()
    assert load(path) == config
