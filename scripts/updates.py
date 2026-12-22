"""Signed native-package updates; no network or privileged work at import time."""

import base64
import hashlib
import json
import os
import platform
import re
import shutil
import stat
import subprocess
import tempfile
import time
from pathlib import Path

REPOSITORY = "Parth-Jadhav-2004/caelum"
RELEASES = f"https://github.com/{REPOSITORY}/releases"
BASE = Path(__file__).resolve().parents[1] / "native/assets"
MAX_PACKAGE = 512 * 1024 * 1024
TARGETS = {
    "ubuntu-24.04": ("ubuntu", "24.04", ".deb"),
    "debian-12": ("debian", "12", ".deb"),
    "ubuntu-26.04": ("ubuntu", "26.04", ".deb"),
    "arch": ("arch", None, ".pkg.tar.zst"),
    "fedora-43": ("fedora", "43", ".rpm"),
}
SAFE_ENV = {"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LANG": "C.UTF-8"}
INSTALL_FAILED = "The package manager could not install Caelum. Check your package manager, then retry."
INSTALL_BUSY = "The package database is locked. Finish other package operations, then retry."


STABLE_VERSION = r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
RC_VERSION = STABLE_VERSION + r"-rc\.([1-9][0-9]*)"
VERSION_PATTERN = STABLE_VERSION + r"(?:-rc\.([1-9][0-9]*))?"


def version_tuple(value):
    match = isinstance(value, str) and re.fullmatch(VERSION_PATTERN, value)
    if not match:
        raise ValueError("Invalid stable or release candidate version")
    major, minor, patch, rc = match.groups()
    return (int(major), int(minor), int(patch), rc is None, int(rc or 0))


def same_build(manifest, info):
    # A promoted package is byte-identical to its accepted RC. The build ID
    # also distinguishes reruns of the same commit.
    return (bool(info.get("build")) and manifest.get("build") == info["build"]
            and manifest["version"].split("-")[0] == info["version"].split("-")[0])


def newer(manifest, info):
    return (version_tuple(manifest["version"]) > version_tuple(info["version"])
            and not same_build(manifest, info))


def installed():
    try:
        info = json.loads((BASE / "release.json").read_text())
        if "rc_number" in info:
            info["version"] += "-rc." + info["rc_number"]
        version_tuple(info["version"])
        if os.name == "nt":
            return info if info.get("target") == "windows-x64" else None
        if info["target"] not in TARGETS or BASE != Path("/opt/caelum/lib/caelum"):
            return None
        if not (BASE / "update-public.pem").is_file():
            return None
        return info
    except (OSError, ValueError, KeyError, TypeError):
        return None


def cache_dir():
    if os.name == "nt":
        return Path(os.environ["LOCALAPPDATA"]) / "Caelum/updates"
    return Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "caelum/updates"


def compatible(info):
    if info["target"] == "windows-x64":
        return os.name == "nt" and platform.machine().lower() in ("amd64", "x86_64")
    distro, release, _ = TARGETS[info["target"]]
    current = platform.freedesktop_os_release()
    return (
        platform.machine() == "x86_64"
        and (current.get("ID") == distro or distro == "arch" and current.get("ID") == "omarchy")
        and (release is None or current.get("VERSION_ID") == release)
        and info["python"]
        == platform.python_version_tuple()[0] + "." + platform.python_version_tuple()[1]
    )


def trusted_public_keys(directory, *, now=None):
    """Trust is installed with the package, never supplied by a download or XDG file.

    Legacy installations without a bundle retain their original pinned key.
    An installed policy is authoritative: malformed/expired policies fail closed.
    """
    directory = Path(directory)
    policy = directory / "update-trust.json"
    if not policy.exists() and not policy.is_symlink():
        return [read_regular(directory / "update-public.pem", 4096)]
    bundle = json.loads(read_regular(policy, 32768))
    if (
        bundle.get("schema") != 1
        or not isinstance(bundle.get("keys"), list)
        or not 1 <= len(bundle["keys"]) <= 4
    ):
        raise ValueError("Invalid installed update trust policy")
    now = int(time.time()) if now is None else now
    keys, seen = [], set()
    for entry in bundle["keys"]:
        if not isinstance(entry, dict) or set(entry) != {
            "id",
            "pem",
            "not_before",
            "not_after",
            "revoked",
        }:
            raise ValueError("Invalid update key record")
        if (
            not isinstance(entry["pem"], str)
            or len(entry["pem"]) > 4096
            or type(entry["revoked"]) is not bool
        ):
            raise ValueError("Invalid update key")
        if (
            any(type(entry[field]) is not int for field in ("not_before", "not_after"))
            or not 0 <= entry["not_before"] < entry["not_after"]
        ):
            raise ValueError("Invalid update key validity")
        identifier = public_key_id(entry["pem"].encode())
        if entry["id"] != identifier or identifier in seen:
            raise ValueError("Update key identity mismatch")
        seen.add(identifier)
        if not entry["revoked"] and entry["not_before"] <= now < entry["not_after"]:
            keys.append(entry["pem"].encode())
    if not keys:
        raise ValueError("No active update verification keys; use a trusted native package")
    return keys


def public_key_id(public):
    if os.name == "nt":
        from cryptography.hazmat.primitives import serialization
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

        key = serialization.load_pem_public_key(public)
        if not isinstance(key, Ed25519PublicKey):
            raise ValueError("An Ed25519 update key is required")
        return hashlib.sha256(key.public_bytes(
            serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo
        )).hexdigest()
    der = subprocess.check_output(
        ["/usr/bin/openssl", "pkey", "-pubin", "-outform", "DER"],
        input=public,
        stderr=subprocess.DEVNULL,
        env=SAFE_ENV,
        timeout=2,
    )
    if len(der) != 44 or not der.startswith(bytes.fromhex("302a300506032b6570032100")):
        raise ValueError("An Ed25519 update key is required")
    return hashlib.sha256(der).hexdigest()


def signature_candidates(signature):
    if len(signature) == 64:
        return {None: signature}
    try:
        bundle = json.loads(signature)
        entries = bundle["signatures"]
        if bundle["schema"] != 1 or not isinstance(entries, list) or not 1 <= len(entries) <= 4:
            raise ValueError()
        result = {}
        for entry in entries:
            identifier = entry["key_id"]
            if (
                not isinstance(identifier, str)
                or not re.fullmatch(r"[0-9a-f]{64}", identifier)
                or identifier in result
            ):
                raise ValueError()
            raw = base64.b64decode(entry["signature"], validate=True)
            if len(raw) != 64:
                raise ValueError()
            result[identifier] = raw
        return result
    except (ValueError, KeyError, TypeError) as error:
        raise ValueError("Invalid update signature bundle") from error


def verify_manifest(raw, signature, info, *, key=None, now=None, channel="stable"):
    if len(raw) > 65536 or not 0 < len(signature) <= 4096:
        raise ValueError("Invalid update signature or metadata size")
    manifest = json.loads(raw)
    if not isinstance(manifest, dict) or manifest.get("schema") != 1:
        raise ValueError("Unsupported update manifest")
    version_tuple(manifest["version"])
    candidate = "-rc." in manifest["version"]
    if candidate and channel != "nightly":
        raise ValueError("Release candidates require the Nightly channel")
    with tempfile.TemporaryDirectory(prefix="caelum-verify-", dir=None if os.name == "nt" else "/tmp") as directory:
        work = Path(directory)
        (work / "manifest").write_bytes(raw)
        signatures = signature_candidates(signature)
        if candidate:
            public = info.get("nightly_public_key")
            if not isinstance(public, str) or not public:
                raise ValueError("This package has no Nightly verification key")
            keys = [public.encode()]
            public_key_id(keys[0])  # Enforce Ed25519 for raw Nightly signatures too.
        else:
            keys = [read_regular(Path(key), 4096)] if key else trusted_public_keys(BASE, now=now)
        verified = False
        for public in keys:
            matching = (
                signatures.get(None)
                if None in signatures
                else signatures.get(public_key_id(public))
            )
            if matching is None:
                continue
            if os.name == "nt":
                from cryptography.exceptions import InvalidSignature
                from cryptography.hazmat.primitives import serialization

                public_key_id(public)  # Enforce Ed25519, including for legacy signatures.
                try:
                    serialization.load_pem_public_key(public).verify(matching, raw)
                except InvalidSignature:
                    continue
                verified = True
                break
            (work / "signature").write_bytes(matching)
            (work / "public.pem").write_bytes(public)
            result = subprocess.run(
                [
                    "/usr/bin/openssl",
                    "pkeyutl",
                    "-verify",
                    "-pubin",
                    "-inkey",
                    str(work / "public.pem"),
                    "-rawin",
                    "-in",
                    str(work / "manifest"),
                    "-sigfile",
                    str(work / "signature"),
                ],
                capture_output=True,
                env=SAFE_ENV,
                timeout=2,
            )
            if result.returncode == 0:
                verified = True
                break
        if not verified:
            raise ValueError("Update signature verification failed; nothing was installed")
    current_time = time.time() if now is None else now
    issued, expires = manifest["issued"], manifest["expires"]
    if not all(type(value) is int for value in (issued, expires)) or not (
        issued - 86400 <= current_time < expires <= issued + 90 * 86400
    ):
        raise ValueError("Update metadata expired or is not yet valid; check your clock")
    if info["target"] not in manifest["assets"]:
        raise PackageUnavailable("No update package for this installation")
    asset = manifest["assets"][info["target"]]
    name = asset["name"]
    if (
        not isinstance(name, str)
        or not re.fullmatch(r"caelum[-_][a-zA-Z0-9._-]+", name)
        or not name.endswith(".exe" if info["target"] == "windows-x64" else TARGETS[info["target"]][2])
        or type(asset["size"]) is not int
        or not 0 < asset["size"] <= MAX_PACKAGE
        or not re.fullmatch(r"[0-9a-f]{64}", asset["sha256"])
    ):
        raise ValueError("Invalid update package metadata")
    return manifest, asset


def fetch(client, url, maximum, output=None):
    size = 0
    chunks = []
    with client.stream("GET", url) as response:
        response.raise_for_status()
        if response.headers.get("content-encoding", "identity").lower() != "identity":
            raise ValueError("Compressed update responses are not supported")
        if response.url.scheme != "https" or any(
            item.url.scheme != "https" for item in response.history
        ):
            raise ValueError("Updates require HTTPS")
        for chunk in response.iter_bytes():
            size += len(chunk)
            if size > maximum:
                raise ValueError("Update download exceeds its size limit")
            if output is None:
                chunks.append(chunk)
            else:
                output.write(chunk)
    return b"".join(chunks)


class PackageUnavailable(ValueError):
    """An authenticated release omits this target."""


def require_https(request):
    if request.url.scheme != "https":
        raise ValueError("Updates require HTTPS")


def network_client(timeout):
    import httpx

    return httpx.Client(
        follow_redirects=True,
        timeout=timeout,
        trust_env=False,
        headers={"Accept-Encoding": "identity"},
        event_hooks={"request": [require_https]},
    )


def fetch_update(client, root, info, *, expected=None, published_assets=None):
    import httpx

    candidate = expected is not None and "-rc." in expected
    raw = fetch(client, root + "update.json", 65536)
    signature = fetch(client, root + "update.json.sig", 64)
    if not candidate and (BASE / "update-trust.json").exists():
        try:
            signature = fetch(client, root + "update-signatures.json", 4096)
        except httpx.HTTPStatusError as error:
            if error.response.status_code != 404:
                raise
    manifest, asset = verify_manifest(raw, signature, info, channel="nightly" if candidate else "stable")
    if expected is not None and manifest["version"] != expected:
        raise ValueError("Signed update version differs from the published release tag")
    if published_assets is not None and asset["name"] not in published_assets:
        raise PackageUnavailable("The release does not contain this package")
    return manifest, {"version": manifest["version"], "raw": raw, "signature": signature}


def nightly_releases(client, info):
    """List published candidates and Latest independently of release-list ordering."""
    import httpx

    api = f"https://api.github.com/repos/{REPOSITORY}/releases"
    stable = None
    try:
        latest = json.loads(fetch(client, api + "/latest", 256 * 1024))
        if (not isinstance(latest, dict) or latest.get("draft") is not False
                or latest.get("prerelease") is not False
                or not isinstance(latest.get("tag_name"), str)
                or not re.fullmatch("v" + STABLE_VERSION, latest["tag_name"])):
            raise ValueError("Invalid latest stable release")
        stable = latest["tag_name"][1:]
    except httpx.HTTPStatusError as error:
        if error.response.status_code != 404:
            raise
    candidates = {}
    truncated = False
    for page in range(1, 6):
        batch = json.loads(fetch(client, api + f"?per_page=20&page={page}", 1024 * 1024))
        if not isinstance(batch, list) or len(batch) > 20:
            raise ValueError("Invalid release list")
        for release in batch:
            if not isinstance(release, dict):
                raise ValueError("Invalid release list entry")
            tag = release.get("tag_name")
            if release.get("draft") is not False or not isinstance(tag, str):
                continue
            if release.get("prerelease") is False and re.fullmatch("v" + STABLE_VERSION, tag):
                if stable is None or version_tuple(tag[1:]) > version_tuple(stable):
                    stable = tag[1:]
                continue
            if release.get("prerelease") is not True or not re.fullmatch("v" + RC_VERSION, tag):
                continue
            names = {asset.get("name") for asset in release.get("assets", [])}
            if {"update.json", "update.json.sig"} <= names:
                candidates[tag[1:]] = names
        if len(batch) < 20:
            break
    else:
        truncated = True
    for version in sorted(candidates, key=version_tuple, reverse=True):
        if stable and version_tuple(version) <= version_tuple(stable):
            break
        if version_tuple(version) > version_tuple(info["version"]):
            yield version, candidates[version]
    if stable and version_tuple(stable) > version_tuple(info["version"]):
        yield stable, None
    if truncated:
        raise ValueError("Nightly check reached the release history limit. Try again later.")


def check(channel="stable"):
    info = installed()
    if not info or not compatible(info):
        raise RuntimeError("Use your package manager for updates to this installation")
    import httpx

    try:
        with network_client(30) as client:
            if channel == "nightly":
                releases = nightly_releases(client, info)
            elif channel == "stable":
                releases = [(None, None)]
            else:
                raise ValueError("Unknown update channel")
            for version, assets in releases:
                root = RELEASES + (f"/download/v{version}/" if version else "/latest/download/")
                try:
                    manifest, update = fetch_update(
                        client, root, info, expected=version, published_assets=assets,
                    )
                except PackageUnavailable:
                    continue
                if newer(manifest, info):
                    return update
                if (same_build(manifest, info)
                        and "-rc." in info["version"] and "-rc." not in manifest["version"]):
                    return {"version": manifest["version"], "installed": True}
                # This build or a newer release is already installed.
                return None
    except httpx.HTTPError as error:
        raise RuntimeError("Could not check updates. Check your connection and try again.") from error
    return None


def stage(update, channel="stable"):
    info = installed()
    if not info or not compatible(info):
        raise RuntimeError("This installation must be updated using its package manager")
    manifest, asset = verify_manifest(update["raw"], update["signature"], info, channel=channel)
    if not newer(manifest, info):
        raise ValueError("Refusing an older or already installed update")
    import httpx

    root = cache_dir()
    root.mkdir(parents=True, exist_ok=True, mode=0o700)
    pending = root / "pending"
    if pending.exists():
        raise RuntimeError("An update is already queued. Retry or discard it in Settings.")
    with tempfile.TemporaryDirectory(prefix="download-", dir=root) as directory:
        work = Path(directory)
        try:
            with network_client(120) as client:
                with (work / asset["name"]).open("wb") as output:
                    fetch(
                        client,
                        RELEASES + f"/download/v{manifest['version']}/" + asset["name"],
                        asset["size"],
                        output,
                    )
        except httpx.HTTPError as error:
            raise RuntimeError("Download failed; no update was queued. Try again.") from error
        verify_package(work / asset["name"], asset)
        (work / "update.json").write_bytes(update["raw"])
        (work / "update.json.sig").write_bytes(update["signature"])
        ready = work / "ready"
        ready.mkdir(mode=0o700)
        for path in list(work.iterdir()):
            if path != ready:
                path.rename(ready / path.name)
        ready.rename(pending)
    return manifest["version"]


def verify_package(path, asset):
    with path.open("rb") as source:
        checksum = hashlib.file_digest(source, "sha256").hexdigest()
    if path.stat().st_size != asset["size"] or checksum != asset["sha256"]:
        raise ValueError("Update package is corrupt; nothing was installed")


def read_regular(path, maximum):
    if os.name == "nt":
        if path.is_symlink():
            raise ValueError("Update files must be regular files")
        flags = os.O_BINARY
    else:
        flags = os.O_NOFOLLOW | os.O_NONBLOCK
    descriptor = os.open(path, os.O_RDONLY | flags)
    with os.fdopen(descriptor, "rb") as source:
        if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):
            raise ValueError("Update files must be regular files")
        data = source.read(maximum + 1)
        if len(data) > maximum:
            raise ValueError("Update file exceeds its size limit")
        return data


def install_verified(pending, channel="stable", version=None):
    """Privileged entry point: trust installed code/key, never caller-supplied commands."""
    info = installed()
    if os.geteuid() != 0 or not info or not compatible(info):
        raise RuntimeError("Updates require the official matching native package")
    raw = read_regular(pending / "update.json", 65536)
    signature = read_regular(pending / "update.json.sig", 4096)
    manifest, asset = verify_manifest(raw, signature, info, channel=channel)
    if version is not None and manifest["version"] != version:
        raise ValueError("The queued update changed. Check again before installing.")
    if not newer(manifest, info):
        raise ValueError("Refusing to downgrade or reinstall Caelum")
    with tempfile.TemporaryDirectory(prefix="caelum-install-", dir="/tmp") as directory:
        package = Path(directory) / asset["name"]
        descriptor = os.open(pending / asset["name"], os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(descriptor, "rb") as source, package.open("wb") as output:
            if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):
                raise ValueError("Update package must be a regular file")
            remaining = asset["size"] + 1
            while remaining:
                chunk = source.read(min(1024 * 1024, remaining))
                if not chunk:
                    break
                output.write(chunk)
                remaining -= len(chunk)
        verify_package(package, asset)
        suffix = TARGETS[info["target"]][2]
        same_version = manifest["version"].split("-")[0] == info["version"].split("-")[0]
        command = {
            ".deb": ["/usr/bin/apt-get", "install", *(["--reinstall"] if same_version else []), "-y", "--", str(package)],
            ".rpm": ["/usr/bin/dnf", "reinstall" if same_version else "install", "-y", "--", str(package)],
            ".pkg.tar.zst": ["/usr/bin/pacman", "-U", "--noconfirm", "--", str(package)],
        }[suffix]
        try:
            subprocess.run(
                command, check=True, env=SAFE_ENV, cwd="/",
                stdin=subprocess.DEVNULL, capture_output=True, text=True,
            )
        except subprocess.CalledProcessError as error:
            output = (error.stdout or "") + (error.stderr or "")
            raise RuntimeError(
                INSTALL_BUSY if "unable to lock database" in output else INSTALL_FAILED
            ) from error
        if manifest.get("build") and not same_build(manifest, installed() or {}):
            raise RuntimeError("The package manager did not install the confirmed Caelum build.")


def pending_update(channel="stable"):
    """Keep downloads removable; only clear authenticated obsolete updates."""
    info = installed()
    pending = cache_dir() / "pending"
    if not pending.is_dir():
        return None
    if not info or not compatible(info):
        return {"state": "unverified", "version": None}
    try:
        manifest, asset = verify_manifest(
            read_regular(pending / "update.json", 65536),
            read_regular(pending / "update.json.sig", 4096), info, channel="nightly",
        )
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
        # Pending status also controls Discard. Invalid/expired metadata must
        # remain discoverable; apply_pending still performs full verification.
        return {"state": "unverified", "version": None}
    excluded = channel != "nightly" and "-rc." in manifest["version"]
    if excluded or not newer(manifest, info):
        confirmed = manifest["version"] if same_build(manifest, info) else info["version"]
        status = None if excluded else {"state": "installed", "version": confirmed}
        if info["target"] == "windows-x64":
            # NSIS can reopen Caelum while the executable is still locked.
            # Preserve the manifest so the next inspection can retry cleanup.
            try:
                (pending / asset["name"]).unlink(missing_ok=True)
            except PermissionError:
                return status
        discard_pending()
        return status
    return {"state": "queued", "version": manifest["version"]}


def apply_pending(channel="stable", version=None):
    info = installed()
    pending = cache_dir() / "pending"
    if not info or not pending.is_dir():
        return "no_update"
    if not compatible(info):
        raise RuntimeError("Use your package manager after changing OS or Python versions")
    manifest, asset = verify_manifest(
        read_regular(pending / "update.json", 65536),
        read_regular(pending / "update.json.sig", 4096),
        info, channel=channel,
    )
    if version is not None and manifest["version"] != version:
        raise ValueError("The queued update changed. Check again before installing.")
    if not newer(manifest, info):
        discard_pending()
        return "no_update"
    verify_package(pending / asset["name"], asset)
    if info["target"] == "windows-x64":
        # The desktop exits after this handoff, releasing its installed files.
        # A cancelled install leaves the verified package available for retry.
        try:
            subprocess.Popen([str(pending / asset["name"])], cwd=pending.parent, close_fds=True,
                             stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except OSError as error:
            raise RuntimeError("Windows could not open the installer. The update is queued for retry.") from error
        return "installer_launched"
    try:
        # stdout belongs exclusively to the sidecar JSON protocol. Inheriting it
        # lets pacman progress break the connection during its own transaction.
        subprocess.run(
            ["/usr/bin/pkexec", "/usr/bin/python3", "-I",
             str(BASE / "updates.py"), str(pending), channel, manifest["version"]],
            check=True, stdin=subprocess.DEVNULL, capture_output=True, text=True,
        )
    except subprocess.CalledProcessError as error:
        if error.returncode in (126, 127):
            message = "Administrator authorization was cancelled or unavailable. Try again."
        else:
            message = INSTALL_BUSY if INSTALL_BUSY in (error.stderr or "") else INSTALL_FAILED
        raise RuntimeError(message) from error
    shutil.rmtree(pending)
    return "installed"


def discard_pending():
    pending = cache_dir() / "pending"
    if pending.exists():
        shutil.rmtree(pending)


if __name__ == "__main__":
    import sys

    try:
        if len(sys.argv) != 4 or sys.argv[2] not in ("stable", "nightly"):
            raise ValueError("Expected a staged update directory")
        install_verified(Path(sys.argv[1]).resolve(strict=True), sys.argv[2], sys.argv[3])
    except RuntimeError as error:
        sys.exit(str(error))
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError):
        sys.exit(
            "Caelum update failed verification or installation; the pending update was retained."
        )
