"""Select PR checks and validate their results for the required native check."""

import json
import os
import subprocess
import sys

OPTIONAL = {"website", "python", "linux", "windows", "installer"}
DESKTOP = {"linux", "windows"}
PACKAGE = DESKTOP | {"installer"}
SITE_DOCS = {"CHANGELOG.md", "SECURITY.md", "docs/privacy.md", ".node-version"}
SITE_TOOLS = {
    "scripts/update-website-release.py",
    "scripts/updates.py",
    "tests/test_website_release.py",
}
DOCS = {
    "README.md",
    "AGENTS.md",
    "CONTRIBUTING.md",
    "DESIGN.md",
    "native/assets/README.md",
    ".github/ISSUE_TEMPLATE/bug.yml",
    ".github/pull_request_template.md",
}
TRUST = {"native/assets/update-public.pem", "native/assets/update-trust.json"}
# These files are also staged by native/packaging/notices.rs.
NOTICES = {"LICENSE", "THIRD_PARTY_NOTICES.md"}
INSTALL = {
    "native/src/main.rs",  # installer shortcuts and install-verified
    "native/src/updates.rs",
    "native/src/ui/release.rs",
    "native/src/blas.rs",
    "native/src/models/nvidia.rs",
    "native/src/local/cuda.rs",
    "native/build.rs",
    "native/.cargo/config.toml",
    "public/licenses/Inter-OFL-1.1.txt",
}
WINDOWS_INSTALL = {
    "native/src/platform/windows.rs",  # startup and Start menu migration
    "native/packaging/windows.nsi",
    "native/assets/caelum.rc",
    "native/assets/icons/icon.ico",
    "scripts/check-windows-upgrade.ps1",
}
LINUX = {
    "native/src/platform/linux.rs",
    "native/src/audio/pulse.rs",
    "native/packaging/linux.rs",
    "native/assets/NotoSans-Regular.ttf",
    "native/assets/NotoSans-OFL-1.1.txt",
    "packaging/io.caelum.Dictation.desktop",
    "packaging/arch/PKGBUILD",
    "scripts/smoke-native-linux.sh",
    "scripts/ci-audio-smoke.sh",
}


def select(paths):
    jobs = set()
    for path in paths:
        if path in TRUST:
            return OPTIONAL.copy()
        if path in NOTICES:
            jobs.update(PACKAGE | {"website"})
        elif path == "website/mark.svg":  # also embedded by native/src/ui/icons.rs
            jobs.update(DESKTOP | {"website"})
        elif path in SITE_DOCS or path.startswith("website/"):
            jobs.add("website")
        elif path in SITE_TOOLS or path == ".github/workflows/website.yml":
            jobs.update({"website", "python"})
        elif path in DOCS or (path.startswith("docs/") and path.endswith((".md", ".png", ".gif"))):
            continue
        elif path.startswith("docs/media/downloads/") and path.endswith(".svg"):
            # README download buttons. The shared website/mark.svg still needs both builds.
            continue
        elif path in LINUX or path.startswith(
            (
                "native/src/platform/linux/",
                "native/assets/icons/hicolor/",
                "native/packaging/notices/linux/",
            )
        ):
            jobs.add("linux")
        elif path in WINDOWS_INSTALL:
            jobs.update({"windows", "installer"})
        elif path.startswith("native/src/platform/windows/"):
            jobs.add("windows")
        elif path in INSTALL or path.startswith(("native/packaging/", "packaging/licenses/")):
            jobs.update(PACKAGE)
        elif path in {
            "native/Cargo.toml",
            "native/Cargo.lock",
            "native/rust-toolchain.toml",
            "native/assets/runtimes.json",
            "native/assets/model_catalog.json",
        }:
            jobs.update(PACKAGE | {"python"})
        elif path.startswith("native/assets/"):
            jobs.update(PACKAGE)
        elif path.startswith(("native/src/", "native/tests/")):
            jobs.update(DESKTOP)
        elif path in {"scripts/candidate_identity.py", ".github/workflows/windows.yml"}:
            jobs.update({"python", "windows", "installer"})
        elif path == "scripts/rustup_bootstrap.py":
            jobs.update({"linux", "python"})
        elif path in {
            "scripts/ci_checks.py",
            ".github/workflows/ci.yml",
            ".github/workflows/release.yml",
            ".github/workflows/gpui.yml",
        }:
            return OPTIONAL.copy()
        elif (
            path
            in {
                "pyproject.toml",
                "uv.lock",
                ".python-version",
                "scripts/check-workflows.sh",
                ".github/workflows/publish.yml",
                ".github/workflows/promotion.yml",
                ".github/workflows/downloads.yml",
            }
            or path.startswith("tests/")
            or (path.startswith("scripts/") and path.endswith(".py"))
        ):
            jobs.add("python")
        else:
            return OPTIONAL.copy()
    return jobs


def skip_preview(environment, previous):
    # Compare both complete trees, even after a force push. Missing history,
    # first builds, redeploys and production hooks must still build.
    if (
        environment != "preview"
        or not previous
        or len(previous) != 40
        or not all(c in "0123456789abcdef" for c in previous)
    ):
        return False
    result = subprocess.run(
        ["git", "diff", "--no-renames", "--name-only", "-z", previous, "HEAD", "--"],
        stdout=subprocess.PIPE,
        check=False,
    )
    if result.returncode or not result.stdout.endswith(b"\0"):
        return False
    return "website" not in select(os.fsdecode(result.stdout[:-1]).split("\0"))


def plan(event, base, head):
    if event == "pull_request" and base and head:
        # Include deletions and both sides of renames, even across routing boundaries.
        diff = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", f"{base}...{head}", "--"]
        )
        if diff and diff.endswith(b"\0"):
            return select(os.fsdecode(diff[:-1]).split("\0"))
    return OPTIONAL.copy()


def validate(needs, separate_installer):
    flags = needs["changes"]["outputs"]
    expected = {"changes", "source"}
    for job in OPTIONAL:
        if flags.get(job) not in ("true", "false"):
            raise ValueError(f"Missing or invalid routing decision for {job}")
        if flags[job] == "true":
            expected.add(job)
    if separate_installer:
        expected.discard("installer")
    for job in sorted(OPTIONAL | {"changes", "source"}):
        result = needs.get(job, {}).get("result")
        allowed = {"success"} if job in expected else {"success", "skipped"}
        if result not in allowed:
            raise ValueError(f"{job}: got {result}, expected {sorted(allowed)}")
        print(f"{job}: {result}")


if __name__ == "__main__":
    if sys.argv[1] == "vercel":
        # Vercel skips only on exit 0.
        sys.exit(
            0 if skip_preview(os.getenv("VERCEL_ENV"), os.getenv("VERCEL_GIT_PREVIOUS_SHA")) else 1
        )
    if sys.argv[1] == "plan":
        jobs = plan(os.environ["GITHUB_EVENT_NAME"], os.getenv("BASE"), os.getenv("HEAD_SHA"))
        for job in sorted(OPTIONAL):
            print(f"{job}={str(job in jobs).lower()}")
    elif sys.argv[1] == "validate":
        validate(json.loads(os.environ["NEEDS"]), os.environ["SEPARATE_INSTALLER"] == "true")
    else:
        sys.exit("Expected plan, validate or vercel")
