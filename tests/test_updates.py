import asyncio
import hashlib
import importlib
import json
import os
import subprocess
import time
from pathlib import Path
from types import SimpleNamespace

import httpx
import pytest
from caelum import updates
from caelum.desktop import install_queued_update
from caelum.service import model_download_feedback, prepare_update


@pytest.fixture
def release(tmp_path, monkeypatch):
    private = tmp_path / "private.pem"
    public = tmp_path / "update-public.pem"
    subprocess.run(
        ["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(private)], check=True
    )
    subprocess.run(
        ["openssl", "pkey", "-in", str(private), "-pubout", "-out", str(public)], check=True
    )
    payload = b"test native package payload"
    now = int(time.time())
    asset = {
        "name": "caelum_0.3.0-1_ubuntu-24.04_amd64.deb",
        "size": len(payload),
        "sha256": hashlib.sha256(payload).hexdigest(),
    }
    manifest = {
        "schema": 1,
        "version": "0.3.0",
        "issued": now,
        "expires": now + 86400,
        "assets": {"ubuntu-24.04": asset},
    }
    info = {"version": "0.2.0", "target": "ubuntu-24.04", "python": "3.12"}
    monkeypatch.setattr(updates, "BASE", tmp_path)
    monkeypatch.setattr(updates, "installed", lambda: info)
    monkeypatch.setattr(updates, "compatible", lambda _: True)
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "data"))

    def signed(value=None, signing_key=private):
        raw = json.dumps(manifest if value is None else value).encode()
        source = tmp_path / "sign-input"
        source.write_bytes(raw)
        signature = tmp_path / "sign-output"
        subprocess.run(
            [
                "openssl",
                "pkeyutl",
                "-sign",
                "-inkey",
                str(signing_key),
                "-rawin",
                "-in",
                str(source),
                "-out",
                str(signature),
            ],
            check=True,
        )
        return {"version": json.loads(raw)["version"], "raw": raw, "signature": signature.read_bytes()}

    return SimpleNamespace(
        private=private,
        public=public,
        payload=payload,
        manifest=manifest,
        asset=asset,
        info=info,
        signed=signed,
        now=now,
    )


def serve(monkeypatch, handler):
    client = httpx.Client

    def make_client(**kwargs):
        return client(transport=httpx.MockTransport(handler), **kwargs)

    monkeypatch.setattr(httpx, "Client", make_client)


def endpoint(release, update, *, package=None):
    def respond(request):
        if request.url.path.endswith("update.json.sig"):
            content = update["signature"]
        elif request.url.path.endswith("update.json"):
            content = update["raw"]
        else:
            assert "/download/v0.3.0/" in request.url.path
            content = release.payload if package is None else package
        return httpx.Response(200, content=content)

    return respond


def test_check_download_stage_and_discard(release, monkeypatch):
    update = release.signed()
    serve(monkeypatch, endpoint(release, update))
    found = updates.check()
    assert found == update
    assert not (updates.cache_dir() / "pending").exists()
    assert updates.stage(found) == "0.3.0"
    pending = updates.cache_dir() / "pending"
    assert (pending / release.asset["name"]).read_bytes() == release.payload
    assert (pending / "update.json").read_bytes() == update["raw"]
    assert pending.stat().st_mode & 0o777 == 0o700
    with pytest.raises(RuntimeError, match="already queued"):
        updates.stage(found)
    updates.discard_pending()
    assert not pending.exists()


@pytest.mark.parametrize("version", ["0.2.0", "0.1.9"])
def test_no_downgrades_or_reinstalls(release, monkeypatch, version):
    release.manifest["version"] = version
    update = release.signed()
    serve(monkeypatch, endpoint(release, update))
    assert updates.check() is None
    with pytest.raises(ValueError, match="older or already installed"):
        updates.stage(update)


@pytest.mark.parametrize("mutation", ["metadata", "signature", "missing-signature"])
def test_bad_signatures_rejected_before_download(release, monkeypatch, mutation):
    update = release.signed()
    if mutation == "metadata":
        update["raw"] = update["raw"].replace(b"0.3.0", b"9.3.0")
    else:
        update["signature"] = b"x" * (64 if mutation == "signature" else 0)
    monkeypatch.setattr(updates, "network_client", lambda _: pytest.fail("unverified download"))
    with pytest.raises(ValueError, match="signature"):
        updates.stage(update)


@pytest.mark.parametrize(
    "kind", ["expired", "future", "long-expiry", "path", "size", "hash", "version"]
)
def test_signed_invalid_metadata_is_rejected(release, kind):
    manifest = release.manifest
    if kind == "expired":
        manifest["expires"] = release.now - 1
    elif kind == "future":
        manifest["issued"] = release.now + 2 * 86400
        manifest["expires"] = release.now + 3 * 86400
    elif kind == "long-expiry":
        manifest["expires"] = release.now + 91 * 86400
    elif kind == "path":
        release.asset["name"] = "../../evil.deb"
    elif kind == "size":
        release.asset["size"] = updates.MAX_PACKAGE + 1
    elif kind == "hash":
        release.asset["sha256"] = "not a hash"
    elif kind == "version":
        manifest["version"] = "0.3.0;whoami"
    update = release.signed()
    with pytest.raises(ValueError):
        updates.verify_manifest(update["raw"], update["signature"], release.info)


@pytest.mark.parametrize("payload", [b"modified native package", b"", b"x" * 100])
def test_corrupt_partial_and_oversized_packages_never_queue(release, monkeypatch, payload):
    update = release.signed()
    serve(monkeypatch, endpoint(release, update, package=payload))
    with pytest.raises(ValueError):
        updates.stage(update)
    assert list(updates.cache_dir().iterdir()) == []


def test_network_failure_keeps_app_unchanged(release, monkeypatch):
    update = release.signed()

    def disconnected(request):
        raise httpx.ConnectError("offline", request=request)

    serve(monkeypatch, disconnected)
    with pytest.raises(RuntimeError, match="Could not check updates"):
        updates.check()
    with pytest.raises(RuntimeError, match="Download failed"):
        updates.stage(update)
    assert list(updates.cache_dir().iterdir()) == []


def test_https_redirect_downgrade_is_blocked_before_request(release, monkeypatch):
    seen = []

    def redirect(request):
        seen.append(str(request.url))
        return httpx.Response(302, headers={"location": "http://insecure.invalid/package"})

    serve(monkeypatch, redirect)
    with pytest.raises(ValueError, match="HTTPS"):
        updates.check()
    assert len(seen) == 1


def test_metadata_response_size_is_bounded(release, monkeypatch):
    serve(monkeypatch, lambda _: httpx.Response(200, content=b"x" * 65537))
    with pytest.raises(ValueError, match="size limit"):
        updates.check()


def test_compressed_response_is_rejected(release, monkeypatch):
    serve(
        monkeypatch,
        lambda _: httpx.Response(200, headers={"content-encoding": "identity, gzip"}, content=b""),
    )
    with pytest.raises(ValueError, match="Compressed"):
        updates.check()


def test_source_installation_does_not_enable_privileged_updates(tmp_path, monkeypatch):
    monkeypatch.setattr(updates, "BASE", tmp_path)
    (tmp_path / "release.json").write_text(
        json.dumps({"version": "0.2.0", "target": "arch", "python": "3.14"})
    )
    (tmp_path / "update-public.pem").write_text("not a production key")
    assert updates.installed() is None


@pytest.mark.parametrize(
    "distro,release_id,machine,python,expected",
    [
        ("ubuntu", "24.04", "x86_64", ("3", "12", "1"), True),
        ("ubuntu", "26.04", "x86_64", ("3", "12", "1"), False),
        ("linuxmint", "24.04", "x86_64", ("3", "12", "1"), False),
        ("ubuntu", "24.04", "aarch64", ("3", "12", "1"), False),
        ("ubuntu", "24.04", "x86_64", ("3", "14", "1"), False),
    ],
)
def test_target_compatibility(distro, release_id, machine, python, expected, monkeypatch):
    monkeypatch.setattr(
        updates.platform,
        "freedesktop_os_release",
        lambda: {
            "ID": distro,
            "VERSION_ID": release_id,
        },
    )
    monkeypatch.setattr(updates.platform, "machine", lambda: machine)
    monkeypatch.setattr(updates.platform, "python_version_tuple", lambda: python)
    assert updates.compatible({"target": "ubuntu-24.04", "python": "3.12"}) is expected


@pytest.mark.parametrize("python,expected", [("3.14", True), ("3.15", False)])
def test_omarchy_uses_arch_packages_with_matching_python(python, expected, monkeypatch):
    monkeypatch.setattr(
        updates.platform,
        "freedesktop_os_release",
        lambda: {
            "ID": "omarchy",
            "ID_LIKE": "arch",
            "VERSION_ID": "4.0.6",
        },
    )
    monkeypatch.setattr(updates.platform, "machine", lambda: "x86_64")
    monkeypatch.setattr(updates.platform, "python_version_tuple", lambda: (*python.split("."), "0"))
    assert updates.compatible({"target": "arch", "python": "3.14"}) is expected


def test_wrong_installation_never_contacts_network(release, monkeypatch):
    monkeypatch.setattr(updates, "compatible", lambda _: False)
    monkeypatch.setattr(updates, "network_client", lambda _: pytest.fail("unexpected network"))
    with pytest.raises(RuntimeError, match="package manager"):
        updates.check()
    with pytest.raises(RuntimeError, match="package manager"):
        updates.stage(release.signed())


def staged(release):
    pending = updates.cache_dir() / "pending"
    pending.mkdir(parents=True)
    update = release.signed()
    (pending / "update.json").write_bytes(update["raw"])
    (pending / "update.json.sig").write_bytes(update["signature"])
    (pending / release.asset["name"]).write_bytes(release.payload)
    return pending


def test_privileged_install_reverifies_and_uses_root_owned_snapshot(release, monkeypatch):
    pending = staged(release)
    monkeypatch.setattr(os, "geteuid", lambda: 0)
    original_run = subprocess.run
    commands = []

    def execute(command, **kwargs):
        if command[0] == "/usr/bin/openssl":
            return original_run(command, **kwargs)
        commands.append(command)
        snapshot = Path(command[-1])
        assert snapshot.parent != pending
        assert snapshot.parent.stat().st_mode & 0o777 == 0o700
        (pending / release.asset["name"]).write_bytes(b"changed after verification")
        assert snapshot.read_bytes() == release.payload
        assert kwargs["env"] == updates.SAFE_ENV
        assert kwargs["cwd"] == "/"
        assert kwargs["capture_output"]
        assert kwargs["stdin"] == subprocess.DEVNULL
        return subprocess.CompletedProcess(command, 0)

    monkeypatch.setattr(subprocess, "run", execute)
    updates.install_verified(pending)
    assert len(commands) == 1
    assert commands[0][:5] == ["/usr/bin/apt-get", "install", "-y", "--", commands[0][-1]]


@pytest.mark.parametrize("tamper", ["package", "manifest", "symlink", "expired", "downgrade"])
def test_tampered_pending_update_cannot_run_package_manager(release, monkeypatch, tamper):
    if tamper == "expired":
        release.manifest["expires"] = release.now - 1
    if tamper == "downgrade":
        release.manifest["version"] = "0.1.0"
    pending = staged(release)
    package = pending / release.asset["name"]
    if tamper == "package":
        package.write_bytes(b"tampered")
    elif tamper == "manifest":
        (pending / "update.json").write_bytes(b"{}")
    elif tamper == "symlink":
        package.unlink()
        source = pending / "other"
        source.write_bytes(release.payload)
        package.symlink_to(source)
    monkeypatch.setattr(os, "geteuid", lambda: 0)
    original_run = subprocess.run

    def execute(command, **kwargs):
        assert command[0] == "/usr/bin/openssl", "Package manager must not run"
        return original_run(command, **kwargs)

    monkeypatch.setattr(subprocess, "run", execute)
    with pytest.raises((ValueError, OSError)):
        updates.install_verified(pending)


def test_cancelled_authorization_keeps_pending_update(release, monkeypatch):
    pending = staged(release)
    original_run = subprocess.run

    def cancelled(command, **kwargs):
        if command[0] == "/usr/bin/openssl":
            return original_run(command, **kwargs)
        assert command[:3] == ["/usr/bin/pkexec", "/usr/bin/python3", "-I"]
        raise subprocess.CalledProcessError(126, command)

    monkeypatch.setattr(subprocess, "run", cancelled)
    with pytest.raises(RuntimeError, match="authorization"):
        updates.apply_pending()
    assert pending.is_dir()


def test_successful_apply_removes_pending(release, monkeypatch):
    pending = staged(release)
    original_run = subprocess.run

    def execute(command, **kwargs):
        if command[0] == "/usr/bin/openssl":
            return original_run(command, **kwargs)
        assert command[0] == "/usr/bin/pkexec"
        assert kwargs["capture_output"]
        assert kwargs["stdin"] == subprocess.DEVNULL

    monkeypatch.setattr(subprocess, "run", execute)
    assert updates.apply_pending() == "installed"
    assert not pending.exists()
    assert updates.apply_pending() == "no_update"


def test_corrupt_pending_never_requests_authorization(release, monkeypatch):
    pending = staged(release)
    (pending / release.asset["name"]).write_bytes(b"tampered")
    original_run = subprocess.run

    def execute(command, **kwargs):
        assert command[0] == "/usr/bin/openssl", "Do not request authorization for corrupt files"
        return original_run(command, **kwargs)

    monkeypatch.setattr(subprocess, "run", execute)
    with pytest.raises(ValueError, match="corrupt"):
        updates.apply_pending()


def test_external_upgrade_clears_obsolete_pending_update(release, monkeypatch):
    pending = staged(release)
    release.info["version"] = "0.3.0"
    assert updates.apply_pending() == "no_update"
    assert not pending.exists()


def test_pending_status_clears_an_already_installed_package(release):
    pending = staged(release)
    assert updates.pending_update() == {"state": "queued", "version": "0.3.0"}
    release.info["version"] = "0.3.0"
    assert updates.pending_update() == {"state": "installed", "version": "0.3.0"}
    assert not pending.exists()


def test_windows_handoff_is_retryable_until_the_new_version_runs(release, monkeypatch):
    release.info["target"] = "windows-x64"
    release.asset["name"] = "caelum-0.3.0-x64-setup.exe"
    release.manifest["assets"] = {"windows-x64": release.asset}
    pending = staged(release)
    installer = pending / release.asset["name"]
    popen = subprocess.Popen
    launches = []

    def launch(command, **kwargs):
        if command[0] == "/usr/bin/openssl":
            return popen(command, **kwargs)
        assert command == [str(installer)]
        launches.append(command)
        if len(launches) == 1:
            raise PermissionError("blocked")

    monkeypatch.setattr(subprocess, "Popen", launch)
    with pytest.raises(RuntimeError, match="queued for retry"):
        updates.apply_pending()
    assert updates.apply_pending() == "installer_launched"
    # Installer was cancelled: reopening the old version must not report success.
    assert updates.pending_update() == {"state": "queued", "version": "0.3.0"}
    installer.write_bytes(b"changed between attempts")
    with pytest.raises(ValueError, match="corrupt"):
        updates.apply_pending()
    assert len(launches) == 2
    installer.write_bytes(release.payload)
    assert updates.apply_pending() == "installer_launched"
    release.info["version"] = "0.3.1"
    assert updates.pending_update() == {"state": "installed", "version": "0.3.1"}
    assert updates.pending_update() is None
    assert not pending.exists()


@pytest.mark.parametrize("invalid", ["expired", "signature", "missing_metadata"])
def test_invalid_queued_update_remains_discardable(release, monkeypatch, invalid):
    pending = staged(release)
    if invalid == "expired":
        monkeypatch.setattr(updates.time, "time", lambda: release.manifest["expires"])
    elif invalid == "signature":
        (pending / "update.json.sig").write_bytes(b"invalid signature")
    else:
        (pending / "update.json").unlink()
    original_run = subprocess.run

    def no_authorization(command, **kwargs):
        assert command[0] == "/usr/bin/openssl", "Invalid downloads must not request installation"
        return original_run(command, **kwargs)

    monkeypatch.setattr(subprocess, "run", no_authorization)
    assert updates.pending_update() == {"state": "unverified", "version": None}
    assert pending.is_dir()
    with pytest.raises((ValueError, OSError)):
        updates.apply_pending()
    assert pending.is_dir()
    updates.discard_pending()
    assert not pending.exists()
    assert updates.pending_update() is None


def test_queued_update_remains_discardable_without_install_metadata(release, monkeypatch):
    pending = staged(release)
    monkeypatch.setattr(updates, "installed", lambda: None)
    assert updates.pending_update() == {"state": "unverified", "version": None}
    updates.discard_pending()
    assert not pending.exists()


def test_installer_output_cannot_enter_sidecar_protocol(release, monkeypatch, capfd):
    import sys

    staged(release)
    original_run = subprocess.run

    def noisy_installer(command, **kwargs):
        if command[0] == "/usr/bin/pkexec":
            command = [sys.executable, "-c", "print('loading packages...')"]
        return original_run(command, **kwargs)

    monkeypatch.setattr(subprocess, "run", noisy_installer)
    assert updates.apply_pending() == "installed"
    assert capfd.readouterr().out == ""


def test_package_database_lock_reports_a_useful_error(release, monkeypatch):
    pending = staged(release)
    monkeypatch.setattr(os, "geteuid", lambda: 0)
    original_run = subprocess.run

    def locked(command, **kwargs):
        if command[0] == "/usr/bin/openssl":
            return original_run(command, **kwargs)
        raise subprocess.CalledProcessError(
            1, command, stderr="error: failed to init transaction (unable to lock database)"
        )

    monkeypatch.setattr(subprocess, "run", locked)
    with pytest.raises(RuntimeError, match="package database is locked"):
        updates.install_verified(pending)
    assert pending.is_dir()


@pytest.mark.parametrize(
    "state,pending,capture",
    [
        ("recording", False, True),
        ("processing", False, False),
        ("refining", True, False),
        ("error", True, False),
        ("model_failed", True, False),
        ("model_ready", False, True),
    ],
)
async def test_busy_dictation_defers_update(state, pending, capture):
    stop = asyncio.Event()
    core = SimpleNamespace(
        control_lock=asyncio.Lock(),
        state=state,
        capture=object() if capture else None,
        work=None,
        pcm=b"audio" if pending else None,
    )
    with pytest.raises(RuntimeError, match="Finish dictation"):
        await prepare_update(core, stop)
    assert not stop.is_set()


@pytest.mark.parametrize("state", ["hidden", "model_ready", "model_failed"])
async def test_idle_dictation_can_stop_for_update(state):
    stop = asyncio.Event()
    core = SimpleNamespace(
        control_lock=asyncio.Lock(), state=state, capture=None, pcm=None, work=None
    )
    assert await prepare_update(core, stop) == {"ok": True}
    assert stop.is_set()
    assert core.stopping


@pytest.mark.parametrize("progress,end", [
    ("downloading", "paused"), ("stalled", "cancelled"), ("verifying", "ready"),
    ("installing", "failed"),
])
async def test_finished_download_no_longer_blocks_idle_shutdown(progress, end):
    core = SimpleNamespace(control_lock=asyncio.Lock(), state="hidden", capture=None, pcm=None, work=None)
    async def event(state):
        core.state = state
    core.event = event
    await model_download_feedback(core, progress)
    assert core.state.startswith("model_")
    await model_download_feedback(core, end)
    assert core.state == ("model_failed" if end == "failed" else "hidden")
    assert await prepare_update(core, asyncio.Event()) == {"ok": True}


def test_restart_stops_daemon_before_installing(release, tmp_path, monkeypatch):
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(tmp_path / "runtime"))
    calls = []
    monkeypatch.setattr("caelum.desktop_services.request", lambda action: calls.append(action))
    def install(channel, version):
        assert channel == "stable" and version is None
        calls.append("install")
        return "installed"

    monkeypatch.setattr(updates, "apply_pending", install)
    assert install_queued_update() == "installed"
    assert calls == ["prepare-update", "install"]


def test_no_install_does_not_request_restart(release, tmp_path, monkeypatch):
    monkeypatch.setenv("XDG_RUNTIME_DIR", str(tmp_path / "runtime"))
    monkeypatch.setattr("caelum.desktop_services.request", lambda _: {})
    monkeypatch.setattr(updates, "apply_pending", lambda *_: "no_update")
    assert install_queued_update() == "no_update"


def test_restart_leaves_active_dictation_untouched(release, monkeypatch):
    def busy(_):
        raise RuntimeError("Finish dictation")

    monkeypatch.setattr("caelum.desktop_services.request", busy)
    monkeypatch.setattr(updates, "apply_pending", lambda: pytest.fail("unexpected install"))
    with pytest.raises(RuntimeError, match="Finish dictation"):
        install_queued_update()


def test_release_signing_round_trip(release, tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "scripts"))
    signer = importlib.import_module("sign_release")
    root = tmp_path / "repo"
    (root / "python/caelum").mkdir(parents=True)
    (root / "python/caelum/update-public.pem").write_bytes(release.public.read_bytes())
    (root / "pyproject.toml").write_text('[project]\nversion="0.3.0"\n')
    monkeypatch.setattr(signer, "ROOT", root)
    assets = tmp_path / "assets"
    assets.mkdir()
    for target, (kind, _) in signer.TARGETS.items():
        name = {
            "deb": f"caelum_0.3.0-1_{target}_amd64.deb",
            "arch": "caelum-0.3.0-1-x86_64.pkg.tar.zst",
            "rpm": "caelum-0.3.0-1.fedora43.x86_64.rpm",
        }[kind]
        (assets / name).write_bytes(release.payload)
    signer.sign(assets, release.private, now=release.now)
    assert set(signer.TARGETS) == {
        "debian-12",
        "ubuntu-24.04",
        "ubuntu-26.04",
        "arch",
        "fedora-43",
    }
    assert set(updates.TARGETS) == set(signer.TARGETS)
    manifest, asset = updates.verify_manifest(
        (assets / "update.json").read_bytes(),
        (assets / "update.json.sig").read_bytes(),
        release.info,
    )
    assert set(manifest["assets"]) == set(signer.TARGETS)
    assert asset == release.asset
    assert manifest["expires"] == release.now + 90 * 86400
    windows_info = {"target": "windows-x64"}
    with pytest.raises(updates.PackageUnavailable):
        updates.verify_manifest((assets / "update.json").read_bytes(),
                                (assets / "update.json.sig").read_bytes(), windows_info)
    installer = assets / "caelum-0.3.0-x64-setup.exe"
    installer.write_bytes(b"windows installer fixture")
    appimage = assets / "caelum-0.3.0-x86_64.AppImage"
    appimage.write_bytes(b"appimage fixture")
    signer.sign(assets, release.private, now=release.now)
    manifest, windows_asset = updates.verify_manifest(
        (assets / "update.json").read_bytes(),
        (assets / "update.json.sig").read_bytes(),
        windows_info,
    )
    assert windows_asset["name"] == installer.name
    assert manifest["assets"]["appimage-x86_64"] == {
        "name": appimage.name,
        "size": len(appimage.read_bytes()),
        "sha256": hashlib.sha256(appimage.read_bytes()).hexdigest(),
    }
    updates.verify_package(installer, windows_asset)
    installer.write_bytes(b"modified")
    with pytest.raises(ValueError, match="corrupt"):
        updates.verify_package(installer, windows_asset)
    (root / "python/caelum/update-public.pem").write_bytes(b"wrong key")
    with pytest.raises(ValueError, match="does not match"):
        signer.sign(assets, release.private)


@pytest.fixture
def nightly(release, tmp_path, monkeypatch):
    key = tmp_path / "nightly.pem"
    subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(key)], check=True)
    release.info["nightly_public_key"] = subprocess.check_output(
        ["openssl", "pkey", "-in", str(key), "-pubout"], text=True)
    rc = "0.3.0-rc.10"
    release.info.update(version="0.3.0-rc.2", build="123.1")
    rc_manifest = {**release.manifest, "version": rc, "build": "456.1"}
    signed_rc = release.signed(rc_manifest, key)
    signed_stable = release.signed({**release.manifest, "build": "456.1"})
    requests = []
    latest = {"draft": False, "prerelease": False, "tag_name": "v0.2.0"}

    def respond(request):
        path = request.url.path
        requests.append(path)
        if path.endswith("/latest"):
            return httpx.Response(200, json=latest)
        if path.endswith("/releases"):
            return httpx.Response(200, json=[{
                "tag_name": f"v{rc}", "prerelease": True, "draft": False,
                "assets": [{"name": name} for name in ("update.json", "update.json.sig", release.asset["name"])],
            }])
        update = signed_rc if f"/download/v{rc}/" in path else signed_stable
        if path.endswith("update.json.sig"):
            return httpx.Response(200, content=update["signature"])
        if path.endswith("update.json"):
            return httpx.Response(200, content=update["raw"])
        assert path.endswith(f"/v{rc}/" + release.asset["name"])
        return httpx.Response(200, content=release.payload)

    serve(monkeypatch, respond)
    return SimpleNamespace(rc=rc, signed=signed_rc, stable=signed_stable, latest=latest,
                           requests=requests, key=key, manifest=rc_manifest)


def test_nightly_check_stage_and_same_version_native_install(release, nightly, monkeypatch):
    found = updates.check("nightly")
    assert found == nightly.signed
    assert updates.stage(found, "nightly") == nightly.rc
    assert updates.pending_update("nightly") == {"state": "queued", "version": nightly.rc}
    pending = updates.cache_dir() / "pending"
    assert (pending / release.asset["name"]).read_bytes() == release.payload
    with pytest.raises(ValueError, match="Nightly channel"):
        updates.apply_pending("stable")
    with pytest.raises(ValueError, match="queued update changed"):
        updates.apply_pending("nightly", "0.3.0-rc.2")
    original = subprocess.run
    commands = []

    def run(command, **kwargs):
        if command[0] == "/usr/bin/openssl":
            return original(command, **kwargs)
        commands.append(command)
        release.info.update(version=nightly.rc, build="456.1")
        return subprocess.CompletedProcess(command, 0)

    monkeypatch.setattr(os, "geteuid", lambda: 0)
    monkeypatch.setattr(subprocess, "run", run)
    with pytest.raises(ValueError, match="Nightly channel"):
        updates.install_verified(pending)
    updates.install_verified(pending, "nightly")
    assert len(commands) == 1 and "--reinstall" in commands[0]
    assert updates.pending_update("nightly") == {"state": "installed", "version": nightly.rc}
    assert updates.check("nightly") is None


def test_promoted_release_upgrades_another_rc_and_recognizes_identical_bytes(release, nightly):
    nightly.latest["tag_name"] = "v0.3.0"
    assert updates.check("nightly") == nightly.stable
    assert all("-rc." not in path for path in nightly.requests)
    nightly.requests.clear()
    assert updates.check() == nightly.stable
    assert all("/latest/download/" in path for path in nightly.requests)
    release.info.update(version=nightly.rc, build="456.1")
    assert updates.check("nightly") == {"version": "0.3.0", "installed": True}
    assert updates.check("stable") == {"version": "0.3.0", "installed": True}


def test_channel_switch_blocks_cached_rc_and_removes_pending_rc(release, nightly):
    found = updates.check("nightly")
    with pytest.raises(ValueError, match="Nightly channel"):
        updates.stage(found)
    updates.stage(found, "nightly")
    assert updates.pending_update("stable") is None
    assert not (updates.cache_dir() / "pending").exists()
    assert updates.apply_pending() == "no_update"


def test_nightly_key_cannot_authorize_stable_and_tag_must_match(release, nightly):
    forged = release.signed(release.manifest, nightly.key)
    with pytest.raises(ValueError, match="verification failed"):
        updates.stage(forged, "nightly")
    nightly.signed.update(release.signed({**nightly.manifest, "version": "0.4.0-rc.1"}, nightly.key))
    with pytest.raises(ValueError, match="differs"):
        updates.check("nightly")


def test_unavailable_target_skips_rc_and_offers_latest_stable(release, nightly):
    release.info["version"] = "0.1.0"
    nightly.signed.update(release.signed({**nightly.manifest, "assets": {}}, nightly.key))
    nightly.stable.update(release.signed({**release.manifest, "version": "0.2.0"}))
    assert updates.check("nightly") == nightly.stable


def test_windows_nightly_handoff_distinguishes_cancelled_and_promoted_builds(release, nightly, monkeypatch):
    release.info["target"] = "windows-x64"
    release.asset["name"] = "caelum-0.3.0-x64-setup.exe"
    windows = {"windows-x64": release.asset}
    nightly.signed.update(release.signed({**nightly.manifest, "assets": windows}, nightly.key))
    nightly.stable.update(release.signed({**release.manifest, "build": "456.1", "assets": windows}))
    found = updates.check("nightly")
    assert updates.stage(found, "nightly") == nightly.rc
    popen = subprocess.Popen
    installers = []

    def launch(command, **kwargs):
        if command[0] == "/usr/bin/openssl":
            return popen(command, **kwargs)
        installers.append(Path(command[0]).name)

    monkeypatch.setattr(subprocess, "Popen", launch)
    assert updates.apply_pending("nightly", nightly.rc) == "installer_launched"
    assert installers == [release.asset["name"]]
    assert updates.pending_update("nightly") == {"state": "queued", "version": nightly.rc}
    release.info.update(version=nightly.rc, build="456.1")
    assert updates.pending_update("nightly") == {"state": "installed", "version": nightly.rc}
    nightly.latest["tag_name"] = "v0.3.0"
    assert updates.check("nightly") == {"version": "0.3.0", "installed": True}
