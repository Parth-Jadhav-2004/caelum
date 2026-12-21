"""Run with uv run --with playwright python website/check_dialog.py after npm run build."""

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

    with urlopen(BASE + "/docs/changelog/") as response:
        notes = response.read().decode()
        assert "## Unreleased" not in notes
        assert f"<h2>{manifest['version']}</h2>" in notes
    installer = next((p["file"] for p in packages if p["manager"] == "exe"), None)
    with urlopen(BASE + "/docs/windows/") as response:
        windows = response.read().decode()
        assert (installer or "No verified Windows installer") in windows
    with urlopen(BASE + "/docs/") as response:
        guide = response.read().decode()
    if manifest["version"] == "0.5.8":
        with urlopen(BASE + "/docs/privacy/") as response:
            assert "Automatic pasting replaces the system clipboard" in response.read().decode()
        assert "Settings &gt; Transcription &gt; Manage keys" in guide
    elif manifest["version"] == "0.5.9":
        assert "Models &gt; Manage keys" in guide
        assert "Settings &gt; Application" in guide
        assert "Copy transcript" in guide

    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge" if os.name == "nt" else None)
        page = browser.new_page()
        page.goto(BASE + "/docs/")
        expect(page.get_by_text(f"Stable release · Caelum {manifest['version']}")).to_be_visible()
        page.goto(BASE)
        page.get_by_role("button", name=f"Download Caelum {manifest['version']}").first.click()
        expect(page.get_by_role("dialog")).to_contain_text(f"Caelum {manifest['version']}")
        page.close()

        browser.close()

    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge" if os.name == "nt" else None)
        # Windows on ARM can expose an x64 user agent under emulation.
        page = browser.new_page(user_agent="Windows NT 10.0; Win64; x64")
        page.add_init_script("""
            Object.defineProperty(navigator, "platform", {value: "Win32"});
            Object.defineProperty(navigator, "userAgentData", {value: {
                getHighEntropyValues: async () => ({architecture: "arm", bitness: "64"})
            }});
        """)
        page.goto(BASE)
        page.get_by_role("button", name="Download Caelum").first.click()
        dialog = page.get_by_role("dialog")
        picker = dialog.get_by_role("combobox")
        expect(dialog).to_contain_text("No build for this processor")
        expect(picker).to_have_text("Choose a package")
        expect(dialog.get_by_role("link", name="Download")).to_have_count(0)
        picker.press("Enter")
        page.keyboard.press("Home")
        page.keyboard.press("Enter")
        for item in packages:
            if item != packages[0]:
                picker.click()
                page.get_by_role("option", name=item["name"], exact=True).click()
            expect(dialog.get_by_text(item["sha256"], exact=True)).to_be_visible()
            link = dialog.get_by_role("link", name="Download")
            expected = manifest["checksumsUrl"].rsplit("/", 1)[0] + "/" + item["file"]
            expect(link).to_have_attribute("href", expected)
            guide = "/docs/windows/" if item["manager"] == "exe" else "/docs/linux/"
            expect(dialog.get_by_role("link", name="Installation guide")).to_have_attribute("href", guide)
        page.keyboard.press("Escape")
        expect(dialog).to_have_count(0)
        page.close()

        page = browser.new_page(user_agent="Linux")
        page.add_init_script("""
            Object.defineProperty(navigator, "platform", {value: "Linux"});
            Object.defineProperty(navigator, "userAgentData", {value: undefined});
        """)
        page.goto(BASE)
        page.get_by_role("button", name="Download Caelum").first.click()
        dialog = page.get_by_role("dialog")
        picker = dialog.get_by_role("combobox")
        expect(picker).to_have_text("Choose a package")
        expect(dialog.get_by_role("link", name="Download")).to_have_count(0)
        picker.click()
        expect(page.get_by_role("option")).to_have_count(len(packages))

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
        page.get_by_role("button", name="Download Caelum").first.click()
        expect(dialog).to_contain_text("Verified downloads are unavailable.")
        expect(picker).to_have_count(0)
        expect(dialog.get_by_role("link")).to_have_count(0)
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
