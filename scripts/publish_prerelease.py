#!/usr/bin/env python3
"""Publish a selected testing candidate or verify its public bytes before signing."""

import argparse
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

from publish_release import GitHub, checksummed_files, public_assets, reconcile, release_notes
from release_candidate import verify
from sign_release import sign, update_verifier, write_manifest


def tag_for(manifest, rc_number):
    if not all(re.fullmatch(r"[1-9][0-9]*", str(manifest[key])) for key in ("run_id", "run_attempt")):
        raise ValueError("Prereleases require a GitHub candidate run and attempt")
    if not re.fullmatch(r"[1-9][0-9]*", rc_number):
        raise ValueError("Choose a positive RC number, for example 1")
    if rc_number != manifest.get("rc_number"):
        raise ValueError("Select the RC number recorded in candidate.json")
    return f"v{manifest['version']}-rc.{rc_number}"


class PrereleaseGitHub(GitHub):
    def create(self, tag, sha, notes):
        # The releases list need not reflect a newly created draft yet. Use the
        # create response (including its immutable ID) instead of listing again.
        result = self.api("repos/{owner}/{repo}/releases", {
            "tag_name": tag, "target_commitish": sha, "draft": True,
            "prerelease": True, "make_latest": "false",
            "name": f"Caelum {tag} · Testing", "body": notes.read_text(),
        })
        if result.get("tag_name") != tag or result.get("draft") is not True:
            raise ValueError("GitHub did not return the requested draft")
        return result

    def publish(self, tag):
        subprocess.run([
            "gh", "release", "edit", tag, "--draft=false", "--prerelease", "--latest=false",
        ], check=True)


def testing_manifest(directory, sha, run_id, run_attempt):
    manifest = verify(directory, sha, run_id, run_attempt)
    if {p.name for p in directory.iterdir()} != set(manifest["files"]) | {"candidate.json"}:
        raise ValueError("Prereleases must not contain production update metadata")
    return manifest


def publish(directory, sha, run_id, run_attempt, rc_number, private_key, github=None):
    manifest = testing_manifest(directory, sha, run_id, run_attempt)
    tag = tag_for(manifest, rc_number)
    notes = (
        release_notes(manifest) + "\nSelect Nightly in Settings → System to install this release candidate. "
        "Use a disposable profile or back up settings and history before testing.\n"
    )
    with public_assets(directory, manifest) as stage:
        sign(stage, private_key, now=manifest["created"], candidate=manifest, nightly=True)
        publish_testing(stage, tag, manifest, notes, github)


def publish_testing(directory, tag, manifest, body, github):
    expected = checksummed_files(directory)
    github = github or PrereleaseGitHub()
    release = github.release(tag)
    latest = github.latest_version()
    if (latest is not None and tuple(map(int, manifest["version"].split("."))) <= latest
            and (release is None or release.get("draft") is not False)):
        raise ValueError("Bump the candidate version above production before publishing to testing")
    github.ensure_tag(tag, manifest["sha"])
    if release is None:
        with tempfile.TemporaryDirectory() as work:
            notes = Path(work) / "release-notes.md"
            notes.write_text(body)
            release = github.create(tag, manifest["sha"], notes)
    if release is None or release.get("prerelease") is not True:
        raise ValueError("Expected a verified GitHub prerelease")
    if release["draft"] and (release.get("body") or "").rstrip() != body.rstrip():
        raise ValueError("Draft belongs to another candidate or its release notes changed")
    present = reconcile(github, tag, directory, expected, release)
    if not release["draft"]:
        print(f"{tag} already published with identical verified assets")
        return
    for name in sorted(set(expected) - present):
        github.upload(tag, directory / name)
    if reconcile(github, tag, directory, expected, release) != set(expected):
        raise ValueError("Prerelease is incomplete; keeping draft")
    github.publish(tag)


def qualification_identity(manifest, rc_number):
    return {
        "tag": tag_for(manifest, rc_number),
        "sha": manifest["sha"],
        "run_id": manifest["run_id"],
        "run_attempt": manifest["run_attempt"],
        "packages": {
            name: info["sha256"] for name, info in manifest["files"].items()
            if not name.startswith("build-info-")
        },
    }


def draft_qualification(directory, sha, run_id, run_attempt, rc_number, output):
    manifest = testing_manifest(directory, sha, run_id, run_attempt)
    record = qualification_identity(manifest, rc_number)
    record.update(windows="", linux="", limitations="")
    with output.open("x", encoding="utf-8") as stream:
        json.dump(record, stream, indent=2)
        stream.write("\n")


def check_qualification(manifest, raw):
    record = json.loads(raw)
    expected = qualification_identity(manifest, manifest["rc_number"])
    if not isinstance(record, dict) or any(record.get(k) != v for k, v in expected.items()):
        raise ValueError("Qualification must match the selected RC and every package")
    for field in ("windows", "linux", "limitations"):
        if not isinstance(record.get(field), str) or not record[field].strip():
            raise ValueError(f"Missing qualification evidence for {field}")


def verify_testing(directory, sha, run_id, run_attempt, rc_number, github=None):
    """Require the exact candidate to have been published to testing before signing."""
    manifest = testing_manifest(directory, sha, run_id, run_attempt)
    tag = tag_for(manifest, rc_number)
    github = github or PrereleaseGitHub()
    release = github.release(tag)
    if release is None or release.get("draft") is not False or release.get("prerelease") is not True:
        raise ValueError("Publish this exact candidate to testing before production")
    with public_assets(directory, manifest) as stage:
        raw = write_manifest(stage, tag[1:], manifest["build"], manifest["created"])
        github.download(tag, "update.json.sig", stage)
        signature = (stage / "update.json.sig").read_bytes()
        update_verifier().verify_manifest(raw.read_bytes(), signature, {
            "target": "windows-x64", "nightly_public_key": manifest["nightly_public_key"],
        }, channel="nightly")
        expected = checksummed_files(stage)
        if reconcile(github, tag, stage, expected, release) != set(expected):
            raise ValueError("Testing release does not match the production candidate")
    print(f"Verified testing release {tag}; production will use the same package bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("channel", choices=("testing", "verify-testing", "draft-qualification"))
    parser.add_argument("directory", type=Path)
    parser.add_argument("sha")
    parser.add_argument("run_id")
    parser.add_argument("run_attempt")
    parser.add_argument("rc_number")
    parser.add_argument("--key", type=Path)
    args = parser.parse_args()
    if args.channel == "draft-qualification":
        draft_qualification(args.directory, args.sha, args.run_id, args.run_attempt,
                            args.rc_number, Path("qualification.json"))
    elif args.channel == "verify-testing":
        manifest = testing_manifest(args.directory, args.sha, args.run_id, args.run_attempt)
        check_qualification(manifest, os.environ.get("QUALIFICATION", ""))
        verify_testing(args.directory, args.sha, args.run_id, args.run_attempt, args.rc_number)
    else:
        if not args.key:
            parser.error("Testing publication requires --key")
        publish(args.directory, args.sha, args.run_id, args.run_attempt, args.rc_number, args.key)
