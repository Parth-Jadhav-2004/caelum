#!/usr/bin/env python3
"""Promote tested bytes, resume drafts, and never replace published release assets."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path
from zipfile import ZipFile, ZipInfo

from release_candidate import ROOT, digest, verify
from sign_release import sign


class GitHub:
    def api(self, path, data=None):
        args = ["gh", "api", path]
        if data is not None:
            args += ["--method", "POST", "--input", "-"]
        paged = data is None and any(key in path for key in ("/assets?", "/matching-refs/", "/releases?"))
        if paged:
            args += ["--paginate", "--slurp"]
        value = subprocess.check_output(args, input=json.dumps(data).encode() if data else None)
        parsed = json.loads(value)
        return [item for page in parsed for item in page] if paged else parsed

    def release(self, tag):
        return self.release_state(tag)[0]

    def release_state(self, tag):
        # Listing avoids treating authentication/network failures as "not found".
        releases = self.api("repos/{owner}/{repo}/releases?per_page=100")
        current = next((r for r in releases if r["tag_name"] == tag), None)
        versions = []
        for release in releases:
            if release["draft"] or release["prerelease"]:
                continue
            name = release["tag_name"]
            if re.fullmatch(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", name):
                versions.append(tuple(map(int, name[1:].split("."))))
        return current, max(versions, default=None)

    def ensure_tag(self, tag, sha):
        """Return whether the tag was created and the release list needs refreshing."""
        refs = self.api(f"repos/{{owner}}/{{repo}}/git/matching-refs/tags/{tag}")
        ref = next((item for item in refs if item["ref"] == f"refs/tags/{tag}"), None)
        if ref is None:
            self.api("repos/{owner}/{repo}/git/refs", {"ref": f"refs/tags/{tag}", "sha": sha})
            return True
        obj = ref["object"]
        while obj["type"] == "tag":
            obj = self.api(f"repos/{{owner}}/{{repo}}/git/tags/{obj['sha']}")["object"]
        if obj["type"] != "commit" or obj["sha"] != sha:
            raise ValueError("Existing version tag points to another commit; publish a new version")
        return False

    def create(self, tag, sha, notes):
        subprocess.run(
            [
                "gh",
                "release",
                "create",
                tag,
                "--draft",
                "--verify-tag",
                "--target",
                sha,
                "--title",
                f"Caelum {tag}",
                "--notes-file",
                str(notes),
            ],
            check=True,
        )

    def download(self, tag, name, directory):
        subprocess.run(
            ["gh", "release", "download", tag, "--pattern", name, "--dir", str(directory)],
            check=True,
        )

    @contextmanager
    def asset_stream(self, tag, name):
        command = ["gh", "release", "download", tag, "--pattern", name, "--output", "-"]
        with subprocess.Popen(command, stdout=subprocess.PIPE) as process:
            try:
                yield process.stdout
            except BaseException:
                # Stop the download immediately if it exceeds the verified size.
                process.kill()
                raise
        if process.returncode:
            raise subprocess.CalledProcessError(process.returncode, command)

    def upload(self, tag, path):
        # Deliberately no --clobber: changed bytes require a new version.
        subprocess.run(["gh", "release", "upload", tag, str(path)], check=True)

    def publish(self, tag):
        subprocess.run(["gh", "release", "edit", tag, "--draft=false", "--latest"], check=True)


@contextmanager
def public_assets(directory, manifest):
    """Stage verified package bytes and deterministic public provenance for either channel."""
    with tempfile.TemporaryDirectory(dir=directory.parent) as work:
        stage = Path(work)
        with ZipFile(stage / "provenance.zip", "w") as archive:
            for name in sorted([*manifest["files"], "candidate.json"]):
                if name.endswith(".json"):
                    # Fixed timestamp and attributes keep the archive identical across retries.
                    archive.writestr(ZipInfo(name), (directory / name).read_bytes())
                else:
                    os.link(directory / name, stage / name)
        yield stage


def checksummed_files(directory):
    entries = {path.name: digest(path) for path in directory.iterdir()}
    (directory / "SHA256SUMS").write_text(
        "".join(f"{info['sha256']}  {name}\n" for name, info in sorted(entries.items()))
    )
    entries["SHA256SUMS"] = digest(directory / "SHA256SUMS")
    return entries


def reconcile(github, tag, expected, release):
    # Fetch all asset pages: large provenance sets must not be silently truncated.
    assets = github.api(f"repos/{{owner}}/{{repo}}/releases/{release['id']}/assets?per_page=100")
    names = [asset["name"] for asset in assets]
    if len(names) != len(set(names)) or set(names) - set(expected):
        raise ValueError("Release has duplicate or unexpected assets")
    for asset in assets:
        name = asset["name"]
        remaining = expected[name]["size"]
        if asset["state"] != "uploaded" or asset["size"] != remaining:
            raise ValueError(
                f"Release asset is incomplete: {name}; remove the failed draft upload before retrying"
            )
        # Read one byte past the local size to detect extra content even if the API size matches.
        checksum = hashlib.sha256()
        with github.asset_stream(tag, name) as stream:
            while chunk := stream.read(min(1024 * 1024, remaining + 1)):
                remaining -= len(chunk)
                if remaining < 0:
                    raise ValueError(f"Release asset exceeds expected size: {name}")
                checksum.update(chunk)
        if remaining or checksum.hexdigest() != expected[name]["sha256"]:
            raise ValueError(f"Release asset differs: {name}; existing assets are never replaced")
    if not release["draft"] and set(names) != set(expected):
        raise ValueError("Published release is incomplete; it cannot be modified by this publisher")
    return set(names)


def release_notes(manifest):
    version = manifest["version"]
    changelog = ROOT / "CHANGELOG.md"
    text = changelog.read_text() if changelog.is_file() else ""
    match = re.search(rf"^## {re.escape(version)}\s*\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not match or not match[1].strip():
        raise ValueError(f"Reviewed release notes are required in CHANGELOG.md for {version}")
    return (
        f"{match[1].strip()}\n\n"
        f"Candidate run `{manifest['run_id']}`, attempt `{manifest['run_attempt']}`, "
        f"source `{manifest['sha']}`. See `provenance.zip` for the candidate and build records.\n"
    )


def publish(directory, sha, run_id, run_attempt, private_key, github=None, legacy_private_key=None):
    manifest = verify(directory, sha, run_id, run_attempt)
    notes = release_notes(manifest)
    with public_assets(directory, manifest) as stage:
        # The candidate's creation time makes signed metadata repeatable across retries.
        sign(stage, private_key, now=manifest["created"], legacy_private_key=legacy_private_key,
             candidate=manifest)
        publish_stable(stage, manifest, notes, github)


def publish_stable(directory, manifest, notes, github):
    tag = "v" + manifest["version"]
    sha = manifest["sha"]
    expected = checksummed_files(directory)
    github = github or GitHub()
    release, latest = github.release_state(tag)
    if latest is not None and tuple(map(int, manifest["version"].split("."))) < latest:
        raise ValueError("Cannot publish an older stable version over a newer release")
    # Check tag before creating a draft, and never force-update it.
    if github.ensure_tag(tag, sha):
        release = github.release(tag)
    if release is None:
        with tempfile.TemporaryDirectory() as work:
            notes_path = Path(work) / "release-notes.md"
            notes_path.write_text(notes)
            github.create(tag, sha, notes_path)
        # Listing can lag a successful create. Retry only the read.
        for delay in (0, 1, 2, 4):
            if delay:
                time.sleep(delay)
            release = github.release(tag)
            if release is not None:
                break
    if release is None:
        raise ValueError("Draft creation could not be verified")
    if release.get("prerelease"):
        raise ValueError("Expected a stable release")
    finalize(github, tag, directory, expected, release, notes)


def finalize(github, tag, directory, expected, release, notes):
    if release["draft"] and (release.get("body") or "").rstrip() != notes.rstrip():
        raise ValueError("Draft belongs to another candidate or its release notes changed")
    present = reconcile(github, tag, expected, release)
    if not release["draft"]:
        print(f"{tag} already published with identical verified assets")
        return
    for name in sorted(set(expected) - present):
        github.upload(tag, directory / name)
    # A newly created prerelease may only be visible by its returned ID.
    testing = release.get("prerelease")
    current = release if testing else github.release(tag)
    if reconcile(github, tag, expected, current) != set(expected):
        kind = "Prerelease" if testing else "Release"
        raise ValueError(f"{kind} is incomplete; keeping draft")
    github.publish(tag)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("sha")
    parser.add_argument("run_id")
    parser.add_argument("run_attempt")
    parser.add_argument("private_key", type=Path)
    parser.add_argument("--legacy-key", type=Path)
    args = parser.parse_args()
    publish(
        args.directory,
        args.sha,
        args.run_id,
        args.run_attempt,
        args.private_key,
        legacy_private_key=args.legacy_key,
    )
