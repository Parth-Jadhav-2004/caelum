#!/usr/bin/env python3
"""Create and sign bounded, expiring native update metadata for a published release."""

import argparse
import base64
import importlib.util
import json
import re
import subprocess
import time
import tomllib
from pathlib import Path

from build_package import ROOT, TARGETS
from release_candidate import digest, package_names


def update_verifier():
    spec = importlib.util.spec_from_file_location(
        "caelum_trust", Path(__file__).resolve().parents[1] / "python/caelum/updates.py"
    )
    verifier = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(verifier)
    verifier.BASE = ROOT / "python/caelum"
    return verifier


def write_manifest(directory, release_version, build, now):
    version = release_version.split("-")[0]
    names = package_names(version)
    appimage = f"caelum-{version}-x86_64.AppImage"
    if (directory / appimage).exists():
        names["appimage-x86_64"] = appimage
    windows = f"caelum-{version}-x64-setup.exe"
    if (directory / windows).exists():
        names["windows-x64"] = windows
    assets = {target: {"name": name, **digest(directory / name)} for target, name in names.items()}
    issued = int(time.time()) if now is None else now
    manifest = directory / "update.json"
    manifest.write_text(
        json.dumps(
            {
                "schema": 1,
                "version": release_version,
                **({"build": build} if build else {}),
                "issued": issued,
                "expires": issued + 90 * 86400,
                "assets": assets,
            },
            sort_keys=True,
            separators=(",", ":"),
        )
    )
    return manifest


def sign(directory, private_key, now=None, legacy_private_key=None, *, candidate=None, nightly=False):
    version = tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]["version"]
    verifier = update_verifier()
    if not re.fullmatch(verifier.STABLE_VERSION, version):
        raise ValueError("Expected a stable base version")
    info = {"target": next(iter(TARGETS))}
    if nightly:
        version += "-rc." + candidate["rc_number"]
        info["nightly_public_key"] = candidate["nightly_public_key"]
    manifest = write_manifest(directory, version, candidate["build"] if candidate else None, now)
    public_key = ROOT / "python/caelum/update-public.pem"
    encoded = subprocess.check_output(
        ["openssl", "pkey", "-in", str(private_key), "-pubout", "-outform", "DER"],
    )
    if len(encoded) != 44 or not encoded.startswith(bytes.fromhex("302a300506032b6570032100")):
        raise ValueError("An Ed25519 signing key is required")
    derived = subprocess.check_output(
        ["openssl", "pkey", "-in", str(private_key), "-pubout"],
    )
    trusted = verifier.trusted_public_keys(ROOT / "python/caelum")
    if nightly:
        if derived.strip() != info["nightly_public_key"].encode().strip():
            raise ValueError("Nightly signing key differs from the key packaged in the candidate")
        if any(derived.strip() == value.strip() for value in [*trusted, public_key.read_bytes()]):
            raise ValueError("Use a separate Nightly signing key")
    elif not any(derived.strip() == value.strip() for value in trusted):
        raise ValueError("Signing key does not match an active public key shipped in Caelum")
    legacy = derived
    if legacy_private_key:
        legacy = subprocess.check_output(
            ["openssl", "pkey", "-in", str(legacy_private_key), "-pubout"]
        )
    if not nightly and legacy.strip() != public_key.read_bytes().strip():
        raise ValueError("Rotation requires the legacy signing key to preserve older updater compatibility")
    entries = []
    for signing_key, public in [(private_key, derived)] + (
        [(legacy_private_key, legacy)] if legacy_private_key else []
    ):
        signature = directory / "update.json.sig"
        subprocess.run(
            [
                "openssl",
                "pkeyutl",
                "-sign",
                "-inkey",
                str(signing_key),
                "-rawin",
                "-in",
                str(manifest),
                "-out",
                str(signature),
            ],
            check=True,
        )
        if nightly:
            verifier.verify_manifest(manifest.read_bytes(), signature.read_bytes(), info,
                                     now=now, channel="nightly")
            return
        identifier = verifier.public_key_id(public)
        if not any(item["key_id"] == identifier for item in entries):
            entries.append(
                {
                    "key_id": identifier,
                    "signature": base64.b64encode(signature.read_bytes()).decode(),
                }
            )
    # The last raw signature is always from the original key for 0.4.0 clients.
    bundle = directory / "update-signatures.json"
    bundle.write_text(
        json.dumps({"schema": 1, "signatures": entries}, sort_keys=True, separators=(",", ":"))
    )
    verifier.verify_manifest(
        manifest.read_bytes(), bundle.read_bytes(), {"target": next(iter(TARGETS))}, now=now
    )
    subprocess.run(
        [
            "openssl",
            "pkeyutl",
            "-verify",
            "-pubin",
            "-inkey",
            str(public_key),
            "-rawin",
            "-in",
            str(manifest),
            "-sigfile",
            str(directory / "update.json.sig"),
        ],
        check=True,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("private_key", type=Path)
    parser.add_argument("--legacy-key", type=Path)
    args = parser.parse_args()
    sign(args.directory, args.private_key, legacy_private_key=args.legacy_key)
