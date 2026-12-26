import subprocess
from pathlib import Path

import pytest

from scripts.ci_checks import plan, select, skip_preview, validate

DESKTOP = {"linux", "windows"}
PACKAGE = DESKTOP | {"installer"}
FULL = PACKAGE | {"python", "website"}


@pytest.mark.parametrize(
    ("paths", "expected"),
    [
        (["README.md"], set()),
        (["docs/install.md", "docs/media/dictation.gif"], set()),
        (["README.md", "docs/media/downloads/windows-x64.svg", "docs/releasing.md"], set()),
        ([".github/ISSUE_TEMPLATE/bug.yml"], set()),
        ([".github/pull_request_template.md"], set()),
        ([".github/pull_request_template.md", ".github/workflows/publish.yml"], {"python"}),
        (["docs/media/downloads/debian-12.svg", "website/mark.svg"], DESKTOP | {"website"}),
        (["docs/media/downloads/unknown.bin"], FULL),
        ([".github/workflows/unknown.yml"], FULL),
        (["docs/privacy.md", "CHANGELOG.md"], {"website"}),
        (["website/app.jsx", "website/package-lock.json"], {"website"}),
        (["scripts/update-website-release.py"], {"website", "python"}),
        (["native/src/ui/home.rs"], DESKTOP),
        (["native/src/platform/linux/input.rs"], {"linux"}),
        (["native/src/platform/windows.rs"], {"windows", "installer"}),
        (["native/packaging/windows.nsi"], {"windows", "installer"}),
        (["native/src/platform/windows/input.rs"], {"windows"}),
        (["native/src/session.rs"], DESKTOP),
        (["SECURITY.md"], {"website"}),
        (["website/mark.svg"], DESKTOP | {"website"}),
        (["scripts/publish_release.py", "native/src/platform/linux.rs"], {"python", "linux"}),
        (["scripts/candidate_identity.py"], {"python", "windows", "installer"}),
        ([".github/workflows/publish.yml"], {"python"}),
        (["scripts/check-windows-upgrade.ps1"], {"windows", "installer"}),
        (["docs/unknown.bin"], FULL),
        (["website/app.jsx", "native/src/ui/setup.rs"], DESKTOP | {"website"}),
        (["website/app.jsx", "native/assets/update-trust.json"], FULL),
        ([".github/workflows/ci.yml"], FULL),
        ([".github/workflows/warm-gpui.yml"], FULL),
        (["uv.lock"], {"python"}),
        (["scripts/updates.py"], {"python", "website"}),
        (["unknown-build-input"], FULL),
    ],
)
def test_routing(paths, expected):
    assert select(paths) == expected


@pytest.mark.parametrize(
    "path",
    [
        "native/src/updates.rs",
        "native/src/ui/release.rs",
        "native/src/main.rs",
        "native/build.rs",
        "native/packaging/runtime.rs",
        "native/src/blas.rs",
        "native/.cargo/config.toml",
        "native/packaging/main.rs",
    ],
)
def test_packaging_inputs(path):
    assert select([path]) == PACKAGE


@pytest.mark.parametrize(
    "path",
    [
        "native/Cargo.lock",
        "native/Cargo.toml",
        "native/assets/runtimes.json",
        "native/rust-toolchain.toml",
        "native/assets/model_catalog.json",
    ],
)
def test_shared_build_inputs(path):
    assert select([path]) == PACKAGE | {"python"}


@pytest.mark.parametrize("path", ["LICENSE", "THIRD_PARTY_NOTICES.md"])
def test_public_package_notices(path):
    assert select([path]) == PACKAGE | {"website"}


@pytest.mark.parametrize(
    "path", ["native/packaging/linux.rs", "native/src/audio/pulse.rs", "packaging/arch/PKGBUILD"]
)
def test_linux_only(path):
    assert select([path]) == {"linux"}


def test_candidate_is_manual_and_runs_full_checks_and_packages():
    workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
    release = (workflows / "release.yml").read_text(encoding="utf-8")
    assert release.split("on:", 1)[1].split("permissions:", 1)[0].strip() == "workflow_dispatch:"
    assert "uses: ./.github/workflows/ci.yml" in release
    assert "separate_installer: true" in release
    assert "uses: ./.github/workflows/windows.yml" in release
    assert "rc_number: ${{ needs.identity.outputs.rc }}" in release
    package, assemble = release.split("\n  package:\n", 1)[1].split("\n  assemble:\n", 1)
    assert "    needs: identity\n" in package
    assert "    needs: [checks, package, windows, identity]\n" in assemble
    for target in ["ubuntu-24.04", "ubuntu-26.04", "debian-12", "arch", "fedora-43"]:
        assert f"target: {target}," in release


@pytest.mark.parametrize("event", ["workflow_dispatch", "workflow_call", "push"])
def test_full_checks_outside_pr(event):
    assert plan(event, "unneeded", "unneeded") == FULL


def test_pr_diff_includes_earlier_commits_and_deleted_rename_source(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)

    def git(*args):
        return subprocess.check_output(
            ["git", "-c", "user.name=CI", "-c", "user.email=ci@example.org", *args], text=True
        ).strip()

    git("init", "-q")
    native = tmp_path / "native/src/ui"
    native.mkdir(parents=True)
    (native / "demo.rs").write_text("demo")
    (native.parent / "updates.rs").touch()
    git("add", ".")
    git("commit", "-qm", "base")
    base = git("rev-parse", "HEAD")
    (tmp_path / "website").mkdir()
    git("rm", "native/src/updates.rs")
    git("mv", "native/src/ui/demo.rs", "website/demo name")
    git("commit", "-qm", "move across scopes")
    moved = git("rev-parse", "HEAD")
    (tmp_path / "README.md").write_text("documentation")
    git("add", ".")
    git("commit", "-qm", "latest commit is docs only")
    head = git("rev-parse", "HEAD")
    assert skip_preview("preview", moved)
    assert not skip_preview("preview", base)
    assert not skip_preview("production", moved)
    assert not skip_preview("preview", head)
    assert not skip_preview("preview", None)
    assert not skip_preview("preview", "0" * 40)
    git("checkout", "-q", "--detach", base)
    (tmp_path / "uv.lock").touch()
    git("add", ".")
    git("commit", "-qm", "unrelated base change")
    assert plan("pull_request", git("rev-parse", "HEAD"), head) == PACKAGE | {"website"}


def results(selected):
    flags = {job: str(job in selected).lower() for job in FULL}
    return {
        "changes": {"result": "success", "outputs": flags},
        "source": {"result": "success"},
        **{job: {"result": "success" if job in selected else "skipped"} for job in FULL},
    }


@pytest.mark.parametrize("selected", [set(), DESKTOP, FULL])
def test_intentional_skips(selected):
    validate(results(selected), False)


@pytest.mark.parametrize("job", sorted(FULL | {"changes", "source"}))
def test_applicable_job_cannot_be_skipped(job):
    needs = results(FULL)
    needs[job]["result"] = "skipped"
    with pytest.raises(ValueError, match=job):
        validate(needs, False)


@pytest.mark.parametrize("result", ["failure", "cancelled", None])
def test_unsuccessful_or_missing_result_is_rejected(result):
    needs = results(FULL)
    if result is None:
        del needs["windows"]
    else:
        needs["windows"]["result"] = result
    with pytest.raises(ValueError, match="windows"):
        validate(needs, False)


def test_missing_decision_is_not_a_skip():
    needs = results(set())
    del needs["changes"]["outputs"]["website"]
    with pytest.raises(ValueError):
        validate(needs, False)


def test_candidate_has_separate_installer_gate():
    needs = results(FULL)
    needs["installer"]["result"] = "skipped"
    validate(needs, True)
