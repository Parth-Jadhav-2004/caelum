"""Exercise promotion and interrupted publication without contacting GitHub."""

import hashlib
import importlib
import io
import json
import re
import shutil
import subprocess
import sys
import time
from contextlib import nullcontext
from pathlib import Path
from zipfile import ZipFile

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
candidate = importlib.import_module("release_candidate")
publisher = importlib.import_module("publish_release")
signer = importlib.import_module("sign_release")
preview = importlib.import_module("publish_prerelease")
resolver = importlib.import_module("resolve_candidate")
rustup_bootstrap = importlib.import_module("rustup_bootstrap")


@pytest.fixture
def arch_recipe():
    return (Path(__file__).resolve().parents[1] / "packaging/arch/PKGBUILD").read_text()


def test_arch_recipe_rejects_stale_release(arch_recipe):
    check = importlib.import_module("check_arch_source").check
    recipe = re.sub(r"^_commit=.*$", "_commit=" + "a" * 40, arch_recipe, flags=re.MULTILINE)
    recipe = re.sub(r"^pkgver=.*$", "pkgver=0.5.9", recipe, flags=re.MULTILINE)
    check(recipe, "a" * 40, "0.5.9")
    with pytest.raises(ValueError, match="_commit"):
        check(recipe, "b" * 40, "0.5.9")
    with pytest.raises(ValueError, match="pkgver"):
        check(recipe, "a" * 40, "0.6.0")


def test_arch_recipe_binds_source(arch_recipe):
    check = importlib.import_module("check_arch_source").check
    sha = re.search(r"^_commit=(.+)$", arch_recipe, re.MULTILINE)[1]
    version = re.search(r"^pkgver=(.+)$", arch_recipe, re.MULTILINE)[1]
    check(arch_recipe, sha, version)
    source = 'source=("git+$url.git#commit=$_commit")'
    without_source = arch_recipe.replace(source, "")
    for recipe in (
        arch_recipe.replace(source, source.replace("$_commit", "b" * 40)),
        without_source,
        arch_recipe + '\n  source=("other")',
        source + "\n" + without_source,
    ):
        with pytest.raises(ValueError, match="source"):
            check(recipe, sha, version)
    with pytest.raises(ValueError, match="url"):
        check(arch_recipe.replace("github.com", "example.org"), sha, version)


@pytest.fixture
def release_candidate(tmp_path, monkeypatch):
    root = tmp_path / "source"
    root.mkdir()
    actual = Path(__file__).resolve().parents[1]
    for name in (
        "pyproject.toml",
        "native/Cargo.toml",
        *candidate.LOCKS,
    ):
        destination = root / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(actual / name, destination)
    monkeypatch.setattr(candidate, "ROOT", root)
    monkeypatch.setattr(publisher, "ROOT", root)
    monkeypatch.setattr(signer, "ROOT", root)
    value = candidate.version()
    (root / "docs").mkdir()
    (root / "CHANGELOG.md").write_text(
        f"# Changelog\n\n## {value}\n\nVerified user-visible changes.\n"
    )
    key = tmp_path / "private.pem"
    subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(key)], check=True)
    subprocess.run(
        [
            "openssl",
            "pkey",
            "-in",
            str(key),
            "-pubout",
            "-out",
            str(root / "native/assets/update-public.pem"),
        ],
        check=True,
    )
    nightly_key = tmp_path / "nightly.pem"
    subprocess.run(["openssl", "genpkey", "-algorithm", "ED25519", "-out", str(nightly_key)], check=True)
    nightly_public = subprocess.check_output(["openssl", "pkey", "-in", str(nightly_key), "-pubout"], text=True)
    identity = {"rc_number": "1", "build": "123.1", "nightly_public_key": nightly_public.strip(),
                "sha": "a" * 40, "version": value, "run_id": "123", "run_attempt": "1",
                "rustup_bootstrap": rustup_bootstrap.identity()}
    monkeypatch.setattr(candidate, "source_identity", lambda: identity)
    assets = tmp_path / "assets"
    assets.mkdir()
    for target, name in candidate.package_names(value).items():
        (assets / name).write_bytes(f"package for {target}".encode())
        info = {
            **identity,
            "target": target,
            "package": name,
            "asset": candidate.digest(assets / name),
            "checks": ["package-install", "native-tests", "isolated-catalog", "gpui-meter"],
            "locks": {
                name: candidate.digest(root / name)["sha256"]
                for name in candidate.LOCKS
            },
        }
        (assets / f"build-info-{target}.json").write_text(json.dumps(info))
    (assets / "build-info-windows-x64.json").write_text(json.dumps({
        **identity, "target": "windows-x64", "source": identity["sha"],
    }))
    for name in candidate.desktop_assets(value):
        (assets / name).write_bytes(name.encode())
    candidate.assemble(assets)
    return assets, identity, key


def test_release_state_uses_one_paginated_snapshot(monkeypatch):
    draft = {"tag_name": "v1.0.0", "draft": True, "prerelease": False}
    stable = {"tag_name": "v0.5.9", "draft": False, "prerelease": False}
    pages = [[stable, {**stable, "tag_name": "v2.0.0", "prerelease": True}],
             [draft, {**stable, "tag_name": "v0.1.0"}]]
    calls = []

    def listing(command, **kwargs):
        calls.append(command)
        return json.dumps(pages)

    monkeypatch.setattr(subprocess, "check_output", listing)
    assert publisher.GitHub().release_state("v1.0.0") == (draft, (0, 5, 9))
    assert len(calls) == 1 and "--paginate" in calls[0] and "--slurp" in calls[0]


class GitHub:
    def __init__(self):
        self.info = None
        self.assets = {}
        self.tag_sha = None
        self.upload_count = 0
        self.interrupt = False
        self.publish_count = 0
        self.latest = None

    def release_state(self, tag):
        return self.release(tag), self.latest

    def ensure_tag(self, tag, sha):
        if self.tag_sha and self.tag_sha != sha:
            raise ValueError("Existing version tag points to another commit")
        self.tag_sha = sha

    def release(self, tag):
        return self.info

    def create(self, tag, sha, notes):
        self.notes = notes.read_text()
        self.info = {"id": 1, "draft": True, "body": self.notes}

    def api(self, path):
        return [
            {"name": name, "state": "uploaded", "size": len(data)}
            for name, data in self.assets.items()
        ]

    def upload(self, tag, path):
        assert path.name not in self.assets, "must not overwrite any asset"
        if self.interrupt and self.upload_count == 2:
            self.interrupt = False
            raise RuntimeError("Interrupted network upload")
        self.assets[path.name] = path.read_bytes()
        self.upload_count += 1

    def download(self, tag, name, directory):
        (directory / name).write_bytes(self.assets[name])

    def asset_stream(self, tag, name):
        return io.BytesIO(self.assets[name])

    def publish(self, tag):
        self.info["draft"] = False
        self.publish_count += 1


class PrereleaseGitHub(GitHub):
    def create(self, tag, sha, notes):
        super().create(tag, sha, notes)
        self.info["prerelease"] = True
        self.tag = tag
        return self.info

    def release(self, tag):
        return self.info if getattr(self, "tag", None) == tag else None


@pytest.mark.parametrize("change", ["exact", "short", "long", "same-size"])
def test_reconcile_checks_stream_even_when_api_size_matches(monkeypatch, change):
    github = GitHub()
    data = b"x" * (1024 * 1024 + 1)
    github.assets["package"] = data
    expected = {"package": {"sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}}
    payload = {
        "exact": data, "short": data[:-1], "long": data + b"extra", "same-size": data[:-1] + b"y",
    }[change]

    class Download(io.BytesIO):
        def read(self, size=-1):
            assert 0 < size <= 1024 * 1024
            assert self.tell() + size <= len(data) + 1
            return super().read(size)

    monkeypatch.setattr(github, "asset_stream", lambda tag, name: Download(payload))
    error = pytest.raises(ValueError, match="differs|exceeds")
    with nullcontext() if change == "exact" else error:
        assert publisher.reconcile(github, "tag", expected, {"id": 1, "draft": True}) == {"package"}


@pytest.mark.parametrize("status", [0, 1])
def test_asset_stream_preserves_binary_and_requires_success(monkeypatch, status):
    popen = subprocess.Popen

    def download(command, **kwargs):
        assert command == ["gh", "release", "download", "tag", "--pattern", "pkg", "--output", "-"]
        script = f"import sys; sys.stdout.buffer.write(bytes(range(256))); sys.exit({status})"
        return popen([sys.executable, "-c", script], **kwargs)

    monkeypatch.setattr(subprocess, "Popen", download)
    github = publisher.GitHub()
    with pytest.raises(subprocess.CalledProcessError) if status else nullcontext():
        with github.asset_stream("tag", "pkg") as stream:
            assert stream.read() == bytes(range(256))


def publish_preview(data, github, rc_number="1"):
    assets, identity, key = data
    preview.publish(assets, identity["sha"], identity["run_id"], identity["run_attempt"],
                    rc_number, key.with_name("nightly.pem"), github)


def test_numbered_prerelease_contains_reviewed_notes_and_verified_public_files(release_candidate):
    assets, identity, _ = release_candidate
    github = PrereleaseGitHub()
    publish_preview(release_candidate, github, "1")
    assert github.tag == f"v{identity['version']}-rc.1"
    assert github.info["prerelease"] and not github.info["draft"]
    assert "Verified user-visible changes." in github.notes
    assert all(identity[key] in github.notes for key in ("sha", "run_id", "run_attempt"))
    packages = set(candidate.package_names(identity["version"]).values())
    packages |= candidate.desktop_assets(identity["version"])
    assert set(github.assets) == packages | {"SHA256SUMS", "provenance.zip", "update.json", "update.json.sig"}
    with ZipFile(io.BytesIO(github.assets["provenance.zip"])) as archive:
        assert set(archive.namelist()) == {p.name for p in assets.glob("*.json")}
        assert all(archive.read(name) == (assets / name).read_bytes() for name in archive.namelist())
    assert all(github.assets[name] == (assets / name).read_bytes() for name in packages)
    assert github.assets["SHA256SUMS"].decode().splitlines() == [
        f"{hashlib.sha256(data).hexdigest()}  {name}"
        for name, data in sorted(github.assets.items()) if name != "SHA256SUMS"
    ]


def test_prerelease_resumes_failed_upload_without_replacing_assets(release_candidate):
    github = PrereleaseGitHub()
    github.interrupt = True
    with pytest.raises(RuntimeError, match="Interrupted"):
        publish_preview(release_candidate, github)
    assert github.info["draft"]
    publish_preview(release_candidate, github)
    uploads = github.upload_count
    publish_preview(release_candidate, github)
    assert github.upload_count == uploads and github.publish_count == 1
    name = next(iter(github.assets))
    github.assets[name] = b"changed"
    with pytest.raises(ValueError, match="incomplete|differs"):
        publish_preview(release_candidate, github)
    assert github.assets[name] == b"changed"


@pytest.mark.parametrize("state", ["missing", "draft", "stable", "changed"])
def test_production_requires_the_same_published_testing_candidate(release_candidate, state):
    github = PrereleaseGitHub()
    if state != "missing":
        publish_preview(release_candidate, github)
        if state == "draft":
            github.info["draft"] = True
        elif state == "stable":
            github.info["prerelease"] = False
        else:
            github.assets["provenance.zip"] = b"wrong candidate"
    assets, identity, _ = release_candidate
    with pytest.raises(ValueError, match="testing|incomplete|differs"):
        preview.verify_testing(assets, identity["sha"], identity["run_id"],
                               identity["run_attempt"], "1", github)


def test_testing_to_production_signs_the_same_packages_without_rebuilding(release_candidate):
    testing = PrereleaseGitHub()
    publish_preview(release_candidate, testing)
    assets, identity, _ = release_candidate
    preview.verify_testing(assets, identity["sha"], identity["run_id"],
                           identity["run_attempt"], "1", testing)
    production = GitHub()
    promote(release_candidate, production)
    for name in testing.assets.keys() - {"SHA256SUMS", "update.json", "update.json.sig"}:
        assert testing.assets[name] == production.assets[name]
    assert "update.json.sig" in production.assets
    testing_manifest = json.loads(testing.assets["update.json"])
    production_manifest = json.loads(production.assets["update.json"])
    assert testing_manifest["version"] == identity["version"] + "-rc.1"
    assert production_manifest["version"] == identity["version"]
    appimage = f"caelum-{identity['version']}-x86_64.AppImage"
    for signed in (testing_manifest, production_manifest):
        assert signed["assets"]["appimage-x86_64"] == {
            "name": appimage,
            **candidate.digest(assets / appimage),
        }
    assert len(testing.assets["update.json.sig"]) == 64


def test_another_rc_does_not_satisfy_production_testing_gate(release_candidate):
    github = PrereleaseGitHub()
    publish_preview(release_candidate, github, "1")
    assets, identity, _ = release_candidate
    with pytest.raises(ValueError, match="RC number recorded"):
        preview.verify_testing(assets, identity["sha"], identity["run_id"],
                               identity["run_attempt"], "2", github)


def test_testing_rejects_a_version_already_in_production(release_candidate):
    github = PrereleaseGitHub()
    github.latest = (999, 0, 0)
    with pytest.raises(ValueError, match="above production"):
        publish_preview(release_candidate, github)
    assert github.info is None and not github.assets


def test_published_testing_rerun_after_production_remains_an_immutable_noop(release_candidate):
    github = PrereleaseGitHub()
    publish_preview(release_candidate, github)
    uploads = github.upload_count
    github.latest = (999, 0, 0)
    publish_preview(release_candidate, github)
    assert github.upload_count == uploads and github.publish_count == 1


def test_rebuilt_attempt_cannot_reuse_previously_tested_candidate(release_candidate):
    github = PrereleaseGitHub()
    publish_preview(release_candidate, github)
    assets, identity, _ = release_candidate
    identity["run_attempt"] = "2"
    identity["build"] = "123.2"
    for path in assets.glob("build-info-*.json"):
        info = json.loads(path.read_text())
        info["run_attempt"] = "2"
        info["build"] = "123.2"
        path.write_text(json.dumps(info))
    (assets / "candidate.json").unlink()
    candidate.assemble(assets)
    with pytest.raises(ValueError, match="incomplete|differs|verification failed"):
        preview.verify_testing(assets, identity["sha"], identity["run_id"], "2", "1", github)


@pytest.mark.parametrize("field,value", [("run_id", "local"), ("run_attempt", "0")])
def test_prerelease_requires_real_run_identity(field, value):
    identity = {"version": "0.4.3", "run_id": "123", "run_attempt": "1", field: value}
    with pytest.raises(ValueError, match="GitHub candidate run"):
        preview.tag_for(identity, "1")


def test_preview_cannot_leak_signed_production_update_metadata(release_candidate):
    assets, _, _ = release_candidate
    (assets / "update.json").write_text("production metadata")
    with pytest.raises(ValueError, match="production update metadata"):
        publish_preview(release_candidate, PrereleaseGitHub())


def test_prerelease_commands_cannot_replace_the_production_latest(monkeypatch, tmp_path):
    commands = []
    monkeypatch.setattr(preview.subprocess, "run", lambda command, **_: commands.append(command))
    github = preview.PrereleaseGitHub()
    def create(path, data):
        assert data["make_latest"] == "false" and data["prerelease"] and data["draft"]
        return {"id": 45, **data}
    monkeypatch.setattr(github, "api", create)
    notes = tmp_path / "notes"
    notes.write_text("Testing")
    assert github.create("v0.5.0-rc.1", "a" * 40, notes)["id"] == 45
    github.publish("v0.5.0-rc.1")
    assert all("--latest=false" in command and "--prerelease" in command for command in commands)
    assert all("--clobber" not in command for command in commands)


@pytest.mark.parametrize("event", ["push", "workflow_dispatch"])
@pytest.mark.parametrize("branch", ["main", "dev"])
def test_candidate_resolution_accepts_successful_integration_builds(event, branch):
    run = {"workflow_id": 42, "head_repository": {"full_name": "owner/caelum"},
           "head_branch": branch, "event": event, "status": "completed",
           "conclusion": "success", "head_sha": "a" * 40, "run_attempt": 1}
    assert resolver.resolve(run, 42, "owner/caelum") == {"sha": "a" * 40, "attempt": 1}


@pytest.mark.parametrize("field,value", [
    ("workflow_id", 43), ("head_repository", {"full_name": "fork/caelum"}),
    ("head_branch", "feature"), ("event", "pull_request"),
    ("status", "in_progress"), ("conclusion", "failure"),
    ("head_sha", "main"), ("run_attempt", 0), ("run_attempt", True),
])
def test_candidate_resolution_rejects_untrusted_or_incomplete_builds(field, value):
    run = {"workflow_id": 42, "head_repository": {"full_name": "owner/caelum"},
           "head_branch": "main", "event": "push", "status": "completed",
           "conclusion": "success", "head_sha": "a" * 40, "run_attempt": 1, field: value}
    with pytest.raises(ValueError, match="successful candidate"):
        resolver.resolve(run, 42, "owner/caelum")


@pytest.mark.parametrize("rc", ["0", "01", "1.1", "-1", "rc.1", ""])
def test_rc_number_must_be_a_positive_integer(rc):
    with pytest.raises(ValueError, match="RC number"):
        preview.tag_for({"run_id": "123", "run_attempt": "2", "version": "0.5.0"}, rc)


def test_production_reuses_manual_dev_run_only_for_identical_merge_tree(tmp_path, monkeypatch):
    output = tmp_path / "outputs"
    candidate, merge = "a" * 40, "b" * 40
    for name, value in {
        "RUN_ID": "123", "CHANNEL": "production", "GH_REPO": "owner/caelum",
        "GITHUB_REF": "refs/heads/main", "GITHUB_SHA": merge,
        "GITHUB_OUTPUT": str(output),
    }.items():
        monkeypatch.setenv(name, value)
    responses = {
        "actions/workflows/release.yml": {"id": 42},
        "actions/runs/123": {
            "workflow_id": 42, "head_repository": {"full_name": "owner/caelum"},
            "head_branch": "dev", "event": "workflow_dispatch", "status": "completed",
            "conclusion": "success", "head_sha": candidate, "run_attempt": 2,
        },
        f"git/commits/{candidate}": {"tree": {"sha": "tested"}},
        "commits/main": {"sha": merge, "commit": {"tree": {"sha": "tested"}}},
    }

    def api(command):
        return json.dumps(responses[command[-1].removeprefix("repos/owner/caelum/")])

    monkeypatch.setattr(resolver.subprocess, "check_output", api)
    resolver.main()
    assert output.read_text().splitlines() == [f"sha={candidate}", "attempt=2", "run_id=123"]
    responses["commits/main"]["commit"]["tree"]["sha"] = "changed"
    with pytest.raises(ValueError, match="exact candidate tree"):
        resolver.main()


def test_testing_verification_rejects_mismatched_rc_and_changed_bytes(release_candidate):
    assets, identity, _ = release_candidate
    args = assets, identity["sha"], identity["run_id"], identity["run_attempt"]
    with pytest.raises(ValueError, match="RC number"):
        preview.verify_testing(*args, "2", PrereleaseGitHub())

    package = next(assets.glob("*.deb"))
    package.write_bytes(package.read_bytes() + b"changed")
    with pytest.raises(ValueError, match="checksum mismatch"):
        preview.verify_testing(*args, "1", PrereleaseGitHub())


def test_publication_cannot_use_a_workflow_dispatched_from_an_old_tag(monkeypatch):
    monkeypatch.setenv("RUN_ID", "123")
    monkeypatch.setenv("CHANNEL", "testing")
    monkeypatch.setenv("GH_REPO", "owner/caelum")
    monkeypatch.setenv("GITHUB_REF", "refs/tags/v0.4.0")
    monkeypatch.setattr(resolver.subprocess, "check_output",
                        lambda _: json.dumps({"default_branch": "main"}).encode())
    with pytest.raises(ValueError, match="integration branch"):
        resolver.main()


def promote(data, github):
    assets, identity, key = data
    publisher.publish(
        assets, identity["sha"], identity["run_id"], identity["run_attempt"], key, github
    )


@pytest.mark.parametrize("visible", [True, False])
def test_draft_visibility_retries_only_reads(release_candidate, monkeypatch, visible):
    from unittest.mock import Mock

    github = GitHub()
    github.create = Mock(wraps=github.create)
    github.release = Mock(side_effect=lambda tag: (
        github.info if visible and github.release.call_count >= 3 else None
    ))
    delays = []
    # Subprocess waits can sleep too. Observe only the publisher's backoff.
    monkeypatch.setattr(publisher, "time", Mock(sleep=delays.append))
    if visible:
        promote(release_candidate, github)
        assert github.publish_count == 1 and delays == [1]
    else:
        with pytest.raises(ValueError, match="Draft creation could not be verified"):
            promote(release_candidate, github)
        assert github.upload_count == 0 and delays == [1, 2, 4]
    github.create.assert_called_once()


def test_interrupted_publication_resumes_then_published_rerun_is_noop(release_candidate):
    github = GitHub()
    github.interrupt = True
    with pytest.raises(RuntimeError, match="Interrupted"):
        promote(release_candidate, github)
    assert github.info["draft"] and github.upload_count == 2
    promote(release_candidate, github)
    assert not github.info["draft"]
    count = github.upload_count
    promote(release_candidate, github)
    assert github.upload_count == count and github.publish_count == 1
    assert {
        "SHA256SUMS",
        "update.json",
        "update.json.sig",
        "provenance.zip",
    } <= github.assets.keys()
    assert "Verified user-visible changes." in github.notes
    assert release_candidate[1]["sha"] in github.notes


def test_published_assets_are_never_replaced(release_candidate):
    github = GitHub()
    promote(release_candidate, github)
    name = next(iter(github.assets))
    github.assets[name] = b"different bytes"
    with pytest.raises(ValueError, match="incomplete|differs"):
        promote(release_candidate, github)
    assert github.assets[name] == b"different bytes"


def test_existing_version_tag_cannot_move(release_candidate):
    github = GitHub()
    github.tag_sha = "b" * 40
    with pytest.raises(ValueError, match="another commit"):
        promote(release_candidate, github)
    assert github.info is None and not github.assets


@pytest.mark.parametrize("failure", ["checksum", "missing", "origin", "expired", "attempt", "lock"])
def test_candidate_verification_rejects_bad_evidence(release_candidate, failure):
    assets, identity, _ = release_candidate
    if failure == "lock":
        (candidate.ROOT / "uv.lock").write_text("changed lockfile")
    elif failure == "checksum":
        next(assets.glob("*.deb")).write_bytes(b"changed package")
    elif failure == "missing":
        next(assets.glob("*.deb")).unlink()
    elif failure == "origin":
        identity = {**identity, "sha": "c" * 40}
    elif failure == "attempt":
        identity = {**identity, "run_attempt": "2"}
    now = int(time.time()) + 8 * 86400 if failure == "expired" else None
    with pytest.raises((ValueError, FileNotFoundError)):
        candidate.verify(assets, identity["sha"], identity["run_id"], identity["run_attempt"], now)


def test_candidate_checks_locks_on_the_last_target(release_candidate):
    assets, identity, _ = release_candidate
    target = next(reversed(candidate.package_names(identity["version"])))
    record = assets / f"build-info-{target}.json"
    info = json.loads(record.read_text())
    info["locks"]["uv.lock"] = "0" * 64
    record.write_text(json.dumps(info))
    (assets / "candidate.json").unlink()
    with pytest.raises(ValueError, match="Candidate lockfile mismatch"):
        candidate.assemble(assets)


def test_promotion_cannot_roll_back_latest_stable(release_candidate):
    github = GitHub()
    github.latest = (999, 0, 0)
    with pytest.raises(ValueError, match="older stable"):
        promote(release_candidate, github)
    assert github.info is None and not github.assets


def test_incomplete_remote_asset_keeps_draft_without_replacing_it(release_candidate, monkeypatch):
    github = GitHub()
    github.interrupt = True
    with pytest.raises(RuntimeError):
        promote(release_candidate, github)
    api = github.api
    monkeypatch.setattr(
        github, "api", lambda path: [{**item, "state": "starter"} for item in api(path)]
    )
    with pytest.raises(ValueError, match="incomplete"):
        promote(release_candidate, github)
    assert github.info["draft"] and github.upload_count == 2 and github.publish_count == 0


def test_release_notes_selects_only_requested_version(tmp_path, monkeypatch):
    monkeypatch.setattr(publisher, "ROOT", tmp_path)
    (tmp_path / "CHANGELOG.md").write_text(
        "# Changelog\n\n## 0.4.1\n\nNew changes.\n\n### Upgrade\n\nInstructions.\n"
        "\n## 0.4.0\n\nOlder changes.\n"
    )
    notes = publisher.release_notes({"version": "0.4.1", "sha": "a"*40, "run_id": "123", "run_attempt": "1"})
    assert "New changes." in notes
    assert "### Upgrade" in notes
    assert "Older changes." not in notes
    with pytest.raises(ValueError, match="Reviewed release notes"):
        publisher.release_notes({"version": "0.5.0"})


def test_promotion_rejects_modified_nightly_signature(release_candidate):
    testing = PrereleaseGitHub()
    publish_preview(release_candidate, testing)
    assets, identity, _ = release_candidate
    testing.assets["update.json.sig"] = b"x" * 64
    with pytest.raises(ValueError, match="signature verification failed"):
        preview.verify_testing(assets, identity["sha"], "123", "1", "1", testing)


def test_assembly_rejects_windows_installer_from_another_attempt(release_candidate):
    assets, _, _ = release_candidate
    path = assets / "build-info-windows-x64.json"
    info = json.loads(path.read_text())
    info["build"] = "123.2"
    path.write_text(json.dumps(info))
    (assets / "candidate.json").unlink()
    with pytest.raises(ValueError, match="Windows candidate provenance"):
        candidate.assemble(assets)


def test_assembly_rejects_unreviewed_rustup_bootstrap(release_candidate):
    assets, _, _ = release_candidate
    path = assets / "build-info-ubuntu-24.04.json"
    info = json.loads(path.read_text())
    info["rustup_bootstrap"]["sha256"] = "0" * 64
    path.write_text(json.dumps(info))
    (assets / "candidate.json").unlink()
    with pytest.raises(ValueError, match="Mixed candidate provenance"):
        candidate.assemble(assets)


def test_nightly_manifest_authenticates_every_native_target(release_candidate):
    from scripts import updates

    assets, identity, _ = release_candidate
    github = PrereleaseGitHub()
    publish_preview(release_candidate, github)
    raw, sig = github.assets["update.json"], github.assets["update.json.sig"]
    for target in [*candidate.TARGETS, "windows-x64"]:
        info = {"target": target, "nightly_public_key": identity["nightly_public_key"]}
        manifest, asset = updates.verify_manifest(raw, sig, info, channel="nightly")
        assert manifest["build"] == identity["build"]
        updates.verify_package(assets / asset["name"], asset)
        with pytest.raises(ValueError, match="Nightly channel"):
            updates.verify_manifest(raw, sig, info)
    appimage = f"caelum-{identity['version']}-x86_64.AppImage"
    assert manifest["assets"]["appimage-x86_64"] == {
        "name": appimage,
        **candidate.digest(assets / appimage),
    }


def test_package_embeds_only_public_nightly_key_and_run_identity(release_candidate, monkeypatch):
    from candidate_identity import candidate_fields

    _, identity, production_key = release_candidate
    monkeypatch.setenv("GITHUB_RUN_ID", "789")
    monkeypatch.setenv("GITHUB_RUN_ATTEMPT", "2")
    monkeypatch.setenv("CAELUM_RC_NUMBER", "10")
    monkeypatch.setenv("CAELUM_NIGHTLY_PUBLIC_KEY", identity["nightly_public_key"].replace("\n", "\r\n"))
    assert candidate_fields() == {"rc_number": "10", "build": "789.2",
                                  "nightly_public_key": identity["nightly_public_key"]}
    monkeypatch.setenv("CAELUM_NIGHTLY_PUBLIC_KEY", production_key.read_text())
    with pytest.raises(ValueError, match="public PEM"):
        candidate_fields()
