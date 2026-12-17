"""Select PR checks and validate their results for the required native check."""

import json
import os
import subprocess
import sys

OPTIONAL = {"website", "python", "linux", "windows", "installer"}
SITE_DOCS = {"CHANGELOG.md", "SECURITY.md", "docs/privacy.md"}
SITE_TOOLS = {"scripts/update-website-release.py", "tests/test_website_release.py"}
DOCS = {"README.md", "AGENTS.md", "CONTRIBUTING.md", "DESIGN.md", "native/assets/README.md"}
SHARED = {"native/assets/update-public.pem", "native/assets/update-trust.json"}


def select(paths):
    jobs = set()
    for path in paths:
        if path in SITE_DOCS or path.startswith("website/"):
            jobs.add("website")
        elif path in SITE_TOOLS:
            jobs.update({"website", "python"})
        elif path in DOCS or path.startswith("docs/"):
            continue
        elif path in SHARED:
            return OPTIONAL.copy()
        elif path == "native/src/platform/linux.rs" or path.startswith(
            "native/src/platform/linux/"
        ):
            jobs.add("linux")
        elif path == "native/src/platform/windows.rs" or path.startswith(
            "native/src/platform/windows/"
        ):
            jobs.update({"windows", "installer"})
        elif path.startswith("native/src/"):
            jobs.update({"linux", "windows", "installer"})
        elif path.startswith("native/"):
            jobs.update({"linux", "windows", "installer", "python"})
        elif path.startswith("tests/"):
            jobs.add("python")
        else:
            # Unknown files, CI, packaging, licenses and shared tooling can affect any build.
            return OPTIONAL.copy()
    return jobs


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
    if sys.argv[1] == "plan":
        jobs = plan(os.environ["GITHUB_EVENT_NAME"], os.getenv("BASE"), os.getenv("HEAD_SHA"))
        for job in sorted(OPTIONAL):
            print(f"{job}={str(job in jobs).lower()}")
    elif sys.argv[1] == "validate":
        validate(json.loads(os.environ["NEEDS"]), os.environ["SEPARATE_INSTALLER"] == "true")
    else:
        sys.exit("Expected plan or validate")
