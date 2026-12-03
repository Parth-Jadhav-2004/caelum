"""Release publication must authenticate every package offered by the website."""

import importlib.util
import io
import json
import urllib.error
from pathlib import Path

import pytest

spec = importlib.util.spec_from_file_location(
    "website_release", Path(__file__).resolve().parents[1] / "scripts/update-website-release.py"
)
website = importlib.util.module_from_spec(spec)
spec.loader.exec_module(website)

FILE = "caelum_0.4.2-1_ubuntu-24.04_amd64.deb"
ARCH = "caelum-0.4.2-1-x86_64.pkg.tar.zst"
APPIMAGE = "caelum-0.4.2-x86_64.AppImage"
BASE = f"{website.GITHUB}/releases/download/v0.4.2/"
TARGETS = {
    FILE: "ubuntu-24.04",
    ARCH: "arch",
    APPIMAGE: "appimage-x86_64",
}


def metadata(names=(FILE,), *, version="0.4.2", sha256="0" * 64):
    return {
        "schema": 1,
        "version": version,
        "issued": 1,
        "expires": 2,
        "assets": {
            TARGETS[name]: {"name": name, "size": 123, "sha256": sha256}
            for name in names
        },
    }


def release(names=(FILE,), *, signature="update.json.sig"):
    asset_names = (*names, "SHA256SUMS", "update.json", signature)
    return {
        "tag_name": "v0.4.2",
        "assets": [
            {"name": name, "size": 123, "browser_download_url": BASE + name}
            for name in asset_names
        ],
    }


def reader(signed=None, missing=None, checksum="f" * 64):
    signed = signed or metadata()

    def read(url, **_kwargs):
        if url.endswith(missing or "NEVER"):
            raise urllib.error.HTTPError(url, 404, "Not Found", {}, None)
        if url.endswith("update.json"):
            body = json.dumps(signed).encode()
        elif url.endswith("SHA256SUMS"):
            body = f"{checksum}  {FILE}\n".encode()
        elif url.endswith(("update.json.sig", "update-signatures.json")):
            body = b"authenticated signature"
        else:
            body = b""
        response = io.BytesIO(body)
        response.status = 200
        return response

    return read


def verified(raw, signature):
    assert signature == b"authenticated signature"
    return json.loads(raw)


def test_published_values_come_from_signed_metadata():
    data = website.build_manifest(release(), reader(checksum="a" * 64), verify=verified)
    assert [item["id"] for item in data["packages"]] == ["ubuntu-2404"]
    assert data["packages"][0]["sha256"] == "0" * 64
    assert data["packages"][0]["size"] == 123
    assert data["version"] == "0.4.2"


def test_missing_signed_target_or_asset_is_omitted():
    signed = metadata((FILE, ARCH))
    data = website.build_manifest(
        release((FILE, ARCH)), reader(signed, missing=ARCH), verify=verified
    )
    assert [item["id"] for item in data["packages"]] == ["ubuntu-2404"]

    unsigned = website.build_manifest(
        release((FILE, ARCH)), reader(metadata((FILE,))), verify=verified
    )
    assert [item["id"] for item in unsigned["packages"]] == ["ubuntu-2404"]


def test_signed_appimage_is_advertised():
    data = website.build_manifest(
        release((FILE, APPIMAGE)), reader(metadata((FILE, APPIMAGE))), verify=verified
    )
    appimage = next(item for item in data["packages"] if item["id"] == "appimage")
    assert appimage["file"] == APPIMAGE
    assert appimage["sha256"] == "0" * 64


@pytest.mark.parametrize("missing", [FILE, "SHA256SUMS", "update.json", "update.json.sig"])
def test_missing_required_assets_abort(missing):
    with pytest.raises((ValueError, KeyError, urllib.error.HTTPError)):
        website.build_manifest(release(), reader(missing=missing), verify=verified)


def test_invalid_signature_and_mismatched_metadata_abort():
    def rejected(_raw, _signature):
        raise ValueError("Update signature verification failed")

    with pytest.raises(ValueError, match="signature verification failed"):
        website.build_manifest(release(), reader(), verify=rejected)
    with pytest.raises(ValueError, match="stable release tag"):
        website.build_manifest(release(), reader(metadata(version="0.4.3")), verify=verified)
    mismatched_size = release()
    mismatched_size["assets"][0]["size"] = 124
    with pytest.raises(ValueError, match="signed package digest"):
        website.build_manifest(mismatched_size, reader(), verify=verified)


def test_unsigned_or_unstable_release_data_aborts():
    for override in ({"draft": True}, {"prerelease": True}, {"tag_name": "v0.5.0-beta.1"}):
        with pytest.raises(ValueError):
            website.build_manifest(release() | override, reader(), verify=verified)
    data = release()
    data["assets"][0]["browser_download_url"] = "https://example.com/package.deb"
    with pytest.raises(ValueError, match="Unexpected asset URL"):
        website.build_manifest(data, reader(), verify=verified)
    duplicate = release()
    duplicate["assets"].append(duplicate["assets"][0].copy())
    with pytest.raises(ValueError, match="duplicate asset names"):
        website.build_manifest(duplicate, reader(), verify=verified)


def test_signature_bundle_is_preferred_during_rotation():
    data = release(signature="update-signatures.json")
    data["assets"].append(
        {
            "name": "update.json.sig",
            "size": 64,
            "browser_download_url": BASE + "update.json.sig",
        }
    )
    requested = []
    read = reader()

    def recording_reader(url, **kwargs):
        requested.append(url)
        return read(url, **kwargs)

    website.build_manifest(data, recording_reader, verify=verified)
    assert BASE + "update-signatures.json" in requested


def test_committed_trust_verifier_authenticates_whole_manifest(monkeypatch):
    calls = []

    class Verifier:
        def verify_manifest(self, raw, signature, info):
            calls.append((raw, signature, info))
            return metadata(), metadata()["assets"]["ubuntu-24.04"]

    monkeypatch.setattr(website, "update_verifier", lambda: Verifier())
    assert website.verify_signed_manifest(b"manifest", b"signature") == metadata()
    assert calls == [(b"manifest", b"signature", {"target": "ubuntu-24.04"})]
