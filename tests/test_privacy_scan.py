import os
import shutil
import subprocess
import sys

from scripts import scan_privacy as scanner


def test_scan_rejects_runtime_files_and_secrets_without_echoing_values(tmp_path):
    database = tmp_path / "history.sqlite3"
    database.write_bytes(b"private transcript")
    key = "gsk_" + "A" * 50
    source = tmp_path / "unexpected.txt"
    source.write_text(key)
    issues = scanner.scan([database, source])
    assert len(issues) == 2
    assert key not in str(issues)
    assert "private transcript" not in str(issues)


def test_examples_and_public_key_are_allowed(tmp_path):
    example = tmp_path / "config.example.toml"
    example.write_text("[desktop]\nhistory_enabled = false")
    public = tmp_path / "update-public.pem"
    public.write_text("-----BEGIN PUBLIC KEY-----\npublic data")
    assert scanner.scan([example, public]) == []


def test_repository_scan_handles_container_ownership_and_other_working_directory(tmp_path):
    # The source job scans the whole checkout. Exercise the CLI against a tiny
    # repository so this also proves that only tracked files are inspected.
    repo = tmp_path / "repo"
    scripts = repo / "scripts"
    scripts.mkdir(parents=True)
    cli = scripts / "scan_privacy.py"
    shutil.copyfile(scanner.__file__, cli)
    subprocess.run(["git", "init", "-q", str(repo)], check=True)
    database = repo / "history.sqlite3"
    database.touch()
    command = [sys.executable, str(cli)]
    env = {**os.environ, "GIT_TEST_ASSUME_DIFFERENT_OWNER": "1"}
    subprocess.run(command, cwd=tmp_path, env=env, check=True)
    subprocess.run(["git", "-C", str(repo), "add", "--force", database.name], check=True)
    result = subprocess.run(command, cwd=tmp_path, env=env, capture_output=True, text=True)
    assert result.returncode != 0
    assert "history.sqlite3: private runtime file" in result.stderr


def test_only_the_exact_compile_flags_can_use_the_cargo_config_exception(tmp_path, monkeypatch):
    path = tmp_path / "config.toml"
    path.write_bytes(b'[env]\r\n_CL_ = "/MD"\r\n')
    assert scanner.scan([path])
    monkeypatch.setattr(scanner, "CARGO_CONFIG", path)
    assert scanner.scan([path]) == []
    path.write_text("[env]\nKEY = 'test'\n", encoding="utf-8")
    assert scanner.scan([path])
    path.write_text("[stt]\n", encoding="utf-8")
    assert scanner.scan([path])
