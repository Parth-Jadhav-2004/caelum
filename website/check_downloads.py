"""Run with uv run --with playwright python website/check_downloads.py after npm run build."""

import json
import os
import subprocess
import time
from pathlib import Path
from urllib.parse import urlsplit
from urllib.request import urlopen
from xml.etree import ElementTree

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parent
BASE = "http://127.0.0.1:31974"


def check():
    manifest = json.loads((ROOT / "release.json").read_text())
    packages = manifest["packages"]
    with urlopen(BASE + "/robots.txt") as response:
        assert "Sitemap: https://caelum.parthjadhav.dev/sitemap.xml" in response.read().decode()
    with urlopen(BASE + "/sitemap.xml") as response:
        locations = ElementTree.parse(response).findall(".//{*}loc")
    assert locations
    for location in locations:
        url = urlsplit(location.text)
        assert (url.scheme, url.netloc) == ("https", "caelum.parthjadhav.dev")
        with urlopen(BASE + url.path) as response:
            assert response.status == 200 and response.url == BASE + url.path
            html = response.read().decode().lower()
            assert not any(word in html for word in ("sha-256", "sha256sum", "checksums")), url.path

    with urlopen(BASE + "/docs/changelog/") as response:
        notes = response.read().decode()
        assert "## Unreleased" not in notes
        assert f"<h2>{manifest['version']}</h2>" in notes
    installer = next((p["file"] for p in packages if p["manager"] == "exe"), None)
    with urlopen(BASE + "/docs/windows/") as response:
        windows = response.read().decode()
        assert (installer or "No Windows installer") in windows
    with urlopen(BASE + "/docs/") as response:
        guide = response.read().decode()
    if manifest["version"] == "0.5.8":
        with urlopen(BASE + "/docs/privacy/") as response:
            assert "Automatic pasting replaces the system clipboard" in response.read().decode()
        assert "Settings &gt; Transcription &gt; Manage keys" in guide
    elif manifest["version"] == "0.5.9":
        assert "select it again in Settings and test it before dictating" in notes
        assert "System default users can continue without this step" in notes
        assert "Get-FileHash" not in notes
        assert "Models &gt; Manage keys" in guide
        assert "Settings &gt; Application" in guide
        assert "Copy transcript" in guide

    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge" if os.name == "nt" else None)
        page = browser.new_page()
        page.goto(BASE + "/docs/")
        expect(page.get_by_text(f"Stable release · Caelum {manifest['version']}")).to_be_visible()
        page.close()

        for platform, agent, target in [
            ("Win32", "Windows NT 10.0; Win64; x64", "windows"),
            ("Linux x86_64", "Linux x86_64 Ubuntu/24.04", "ubuntu-2404"),
            ("Linux x86_64", "Linux x86_64 Ubuntu/26.04", "ubuntu-2604"),
            ("Linux x86_64", "Linux x86_64 Debian/12", "debian-12"),
            ("Linux x86_64", "Linux x86_64 Arch Linux", "arch"),
            ("Linux x86_64", "Linux x86_64 Fedora/43", "fedora"),
        ]:
            item = next((p for p in packages if p["id"] == target), None)
            if not item:
                continue
            page = browser.new_page(user_agent=agent)
            page.add_init_script(f"""
                Object.defineProperty(navigator, "platform", {{value: "{platform}"}});
                Object.defineProperty(navigator, "userAgentData", {{value: {{
                    getHighEntropyValues: async () => ({{architecture: "x86", bitness: "64"}})
                }}}});
            """)
            expected = manifest["checksumsUrl"].rsplit("/", 1)[0] + "/" + item["file"]
            page.route("https://github.com/**", lambda route: route.fulfill(
                headers={"Content-Disposition": "attachment; filename=test.bin"}, body="test"
            ))
            page.goto(BASE)
            link = page.get_by_role("link", name="Download Caelum")
            expect(link).to_have_attribute("href", expected)
            expect(link).to_have_text("Download Caelum")
            expect(page.locator(".hero .downloads")).to_have_count(0)
            with page.expect_download() as download:
                link.click()
            assert download.value.url == expected
            expect(page.get_by_role("dialog")).to_have_count(0)
            expect(page.locator("#packages")).to_have_count(0)
            page.close()

        # Windows on ARM can expose an x64 user agent under emulation.
        page = browser.new_page(user_agent="Windows NT 10.0; Win64; x64")
        page.add_init_script("""
            Object.defineProperty(navigator, "platform", {value: "Win32"});
            Object.defineProperty(navigator, "userAgentData", {value: {
                getHighEntropyValues: async () => ({architecture: "arm", bitness: "64"})
            }});
        """)
        page.goto(BASE)
        link = page.get_by_role("link", name="Download Caelum")
        expect(link).to_have_count(0)
        page.get_by_role("button", name="Download Caelum").press("Enter")
        expect(page.get_by_text("No build for this processor.", exact=False)).to_be_visible()
        expect(page.locator("#packages a[download]")).to_have_count(len(packages))
        for item in packages:
            expected = manifest["checksumsUrl"].rsplit("/", 1)[0] + "/" + item["file"]
            package = page.get_by_role("link", name=item["name"], exact=True)
            expect(package).to_have_attribute("href", expected)
        page.close()

        page = browser.new_page(user_agent="Linux")
        page.add_init_script("""
            Object.defineProperty(navigator, "platform", {value: "Linux"});
            Object.defineProperty(navigator, "userAgentData", {value: undefined});
        """)
        page.goto(BASE)
        page.get_by_role("button", name="Download Caelum").click()
        expect(page.get_by_role("link", name="Download Caelum")).to_have_count(0)
        expect(page.locator("#packages a[download]")).to_have_count(len(packages))

        # The manifest is bundled at build time. Remove its inventory key
        # only in this browser, leaving the signed release and build intact.
        def without_inventory(route):
            response = route.fetch()
            body = response.body()
            before, marker, after = body.partition(manifest["checksumsUrl"].encode())
            if marker:
                after = after.replace(b"packages", b"missingInventory", 1)
            route.fulfill(response=response, body=before + marker + after)

        page.route("**/*.js", without_inventory)
        page.reload()
        expect(page.get_by_text("Downloads are unavailable.")).to_be_visible()
        expect(page.locator("#packages")).to_have_count(0)
        expect(page.get_by_role("link", name="Download Caelum")).to_have_count(0)
        browser.close()


if __name__ == "__main__":
    server = subprocess.Popen(
        ["node", "node_modules/next/dist/bin/next", "start", "-H", "127.0.0.1", "-p", "31974"],
        cwd=ROOT,
    )
    try:
        for _ in range(100):
            if server.poll() is not None:
                raise RuntimeError("Next server exited")
            try:
                with urlopen(BASE, timeout=1):
                    break
            except OSError:
                time.sleep(0.1)
        check()
    finally:
        server.terminate()
        server.wait()
