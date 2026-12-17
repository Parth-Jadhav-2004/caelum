import subprocess

import pytest

from scripts.ci_checks import plan, select, validate

DESKTOP = {"linux", "windows", "installer"}
FULL = DESKTOP | {"python", "website"}


@pytest.mark.parametrize(
    ("paths", "expected"),
    [
        (["README.md", "docs/install.md", "docs/media/dictation.gif"], set()),
        (["docs/privacy.md", "CHANGELOG.md"], {"website"}),
        (["website/app.jsx", "website/package-lock.json"], {"website"}),
        (["scripts/update-website-release.py"], {"website", "python"}),
        (["native/src/ui/home.rs"], DESKTOP),
        (["native/src/platform/linux/input.rs"], {"linux"}),
        (["native/src/platform/windows.rs"], {"windows", "installer"}),
        (["native/packaging/windows.nsi"], DESKTOP | {"python"}),
        (["website/app.jsx", "native/src/ui/setup.rs"], DESKTOP | {"website"}),
        (["website/app.jsx", "native/assets/update-trust.json"], FULL),
        ([".github/workflows/ci.yml"], FULL),
        (["uv.lock"], FULL),
        (["scripts/updates.py"], FULL),
        (["unknown-build-input"], FULL),
    ],
)
def test_routing(paths, expected):
    assert select(paths) == expected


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
    git("add", ".")
    git("commit", "-qm", "base")
    base = git("rev-parse", "HEAD")
    (tmp_path / "website").mkdir()
    git("mv", "native/src/ui/demo.rs", "website/demo name")
    git("commit", "-qm", "move across scopes")
    (tmp_path / "README.md").write_text("documentation")
    git("add", ".")
    git("commit", "-qm", "latest commit is docs only")
    head = git("rev-parse", "HEAD")
    git("checkout", "-q", "--detach", base)
    (tmp_path / "uv.lock").touch()
    git("add", ".")
    git("commit", "-qm", "unrelated base change")
    assert plan("pull_request", git("rev-parse", "HEAD"), head) == DESKTOP | {"website"}


def results(selected):
    flags = {job: str(job in selected).lower() for job in FULL}
    return {
        "changes": {"result": "success", "outputs": flags},
        "source": {"result": "success"},
        **{job: {"result": "success" if job in selected else "skipped"} for job in FULL},
    }


@pytest.mark.parametrize("selected", [set(), {"website"}, DESKTOP, FULL])
def test_intentional_skips(selected):
    validate(results(selected), False)


@pytest.mark.parametrize("job", sorted(FULL | {"changes", "source"}))
@pytest.mark.parametrize("result", ["failure", "cancelled", "skipped", None])
def test_applicable_job_must_succeed(job, result):
    needs = results(FULL)
    if result is None:
        del needs[job]
    else:
        needs[job]["result"] = result
    with pytest.raises((KeyError, ValueError)):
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
    with pytest.raises(ValueError):
        validate(needs, False)
