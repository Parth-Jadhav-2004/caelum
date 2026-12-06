#!/usr/bin/env python3
"""Generate the website's download manifest from signed, reachable stable assets.

Never guesses a URL for an unpublished target. Requires no third-party packages.
Run from the repository root before publishing the website.
"""

import argparse
import importlib.util
import json
import os
import re
import urllib.error
import urllib.request
from pathlib import Path

REPOSITORY = "Parth-Jadhav-2004/caelum"
GITHUB = f"https://github.com/{REPOSITORY}"
ROOT = Path(__file__).resolve().parents[1]
TARGETS = (
    (
        "appimage",
        "Linux AppImage",
        "appimage",
        "appimage-x86_64",
        r"caelum-{version}-x86_64\.AppImage",
    ),
    ("windows", "Windows x64", "exe", "windows-x64", r"caelum-{version}-x64-setup\.exe"),
    (
        "ubuntu-2404",
        "Ubuntu 24.04",
        "apt",
        "ubuntu-24.04",
        r"caelum_{version}-\d+_ubuntu-24\.04_amd64\.deb",
    ),
    (
        "ubuntu-2604",
        "Ubuntu 26.04",
        "apt",
        "ubuntu-26.04",
        r"caelum_{version}-\d+_ubuntu-26\.04_amd64\.deb",
    ),
    (
        "debian-12",
        "Debian 12",
        "apt",
        "debian-12",
        r"caelum_{version}-\d+_debian-12_amd64\.deb",
    ),
    ("arch", "Arch Linux", "pacman", "arch", r"caelum-{version}-\d+-x86_64\.pkg\.tar\.zst"),
    (
        "fedora",
        "Fedora 43",
        "dnf",
        "fedora-43",
        r"caelum-{version}-\d+\.fedora43\.x86_64\.rpm",
    ),
)


def request(url, *, method="GET", api=False):
    headers = {"User-Agent": "caelum-website-release-manifest"}
    if api and os.environ.get("GH_TOKEN"):
        headers["Authorization"] = f"Bearer {os.environ['GH_TOKEN']}"
    return urllib.request.urlopen(
        urllib.request.Request(url, headers=headers, method=method), timeout=30
    )


def update_verifier():
    spec = importlib.util.spec_from_file_location(
        "caelum_website_trust", ROOT / "python/caelum/updates.py"
    )
    verifier = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(verifier)
    verifier.BASE = ROOT / "python/caelum"
    return verifier


def verify_signed_manifest(raw, signature):
    # Every signed release contains this canonical target. Selecting it lets the
    # updater's established verifier authenticate and validate the whole manifest.
    manifest, _ = update_verifier().verify_manifest(
        raw, signature, {"target": "ubuntu-24.04"}
    )
    return manifest


def build_manifest(release, read=request, verify=verify_signed_manifest):
    tag = release.get("tag_name", "")
    if (
        release.get("draft")
        or release.get("prerelease")
        or not re.fullmatch(r"v\d+\.\d+\.\d+", tag)
    ):
        raise ValueError("Expected a published stable semantic-version release")
    version = tag[1:]
    base = f"{GITHUB}/releases/download/{tag}/"
    names = [asset.get("name") for asset in release.get("assets", [])]
    if any(not isinstance(name, str) for name in names) or len(names) != len(set(names)):
        raise ValueError("Release has invalid or duplicate asset names")
    assets = dict(zip(names, release["assets"], strict=True))

    def asset_url(name):
        asset = assets[name]
        expected = base + name
        if asset["browser_download_url"] != expected:
            raise ValueError(f"Unexpected asset URL: {name}")
        return expected

    with read(asset_url("update.json")) as response:
        raw = response.read()
    signature_name = (
        "update-signatures.json" if "update-signatures.json" in assets else "update.json.sig"
    )
    with read(asset_url(signature_name)) as response:
        signature = response.read()
    signed = verify(raw, signature)
    if signed.get("version") != version or not isinstance(signed.get("assets"), dict):
        raise ValueError("Signed metadata does not match the stable release tag")
    with read(asset_url("SHA256SUMS"), method="HEAD") as response:
        if response.status != 200:
            raise ValueError("Unreachable checksum list")
    packages = []
    for target, label, manager, signed_target, pattern in TARGETS:
        info = signed["assets"].get(signed_target)
        if info is None:
            continue
        if not isinstance(info, dict):
            raise ValueError(f"Invalid signed package metadata: {signed_target}")
        name = info.get("name")
        if not isinstance(name, str) or not re.fullmatch(
            pattern.format(version=re.escape(version)), name
        ):
            raise ValueError(f"Unexpected signed package name: {signed_target}")
        if name not in assets:
            continue
        try:
            with read(asset_url(name), method="HEAD") as response:
                if response.status != 200:
                    raise ValueError(f"Unreachable package: {name}")
        except urllib.error.HTTPError as error:
            if error.code == 404:
                continue  # A deleted/unpublished asset must never become a download option.
            raise
        size, sha256 = info.get("size"), info.get("sha256")
        if (
            type(size) is not int
            or not 0 < size <= 512 * 1024 * 1024
            or assets[name].get("size") != size
            or not isinstance(sha256, str)
            or not re.fullmatch(r"[a-f0-9]{64}", sha256)
        ):
            raise ValueError(f"Invalid signed package digest: {name}")
        packages.append(
            {
                "id": target,
                "name": label,
                "manager": manager,
                "file": name,
                "size": size,
                "sha256": sha256,
            }
        )
    if not packages:
        raise ValueError("No reachable, signed packages; refusing to publish")
    return {
        "version": version,
        "releaseUrl": f"{GITHUB}/releases/tag/{tag}",
        "checksumsUrl": base + "SHA256SUMS",
        "packages": packages,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output", type=Path, default=Path(__file__).resolve().parents[1] / "website/release.json"
    )
    args = parser.parse_args()
    with request(
        f"https://api.github.com/repos/{REPOSITORY}/releases/latest", api=True
    ) as response:
        release = json.load(response)
    manifest = build_manifest(release)
    # Build fully before replacing an existing manifest, including on request failures.
    args.output.write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"Website: v{manifest['version']}, {len(manifest['packages'])} verified packages")


if __name__ == "__main__":
    main()
