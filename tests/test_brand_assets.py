import struct
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ICONS = ROOT / "native/assets/icons"
SVG = "{http://www.w3.org/2000/svg}"


def test_caelum_mark_is_consistent_across_surfaces():
    paths = [
        ICONS / "hicolor/scalable/apps/caelum.svg",
        ICONS / "hicolor/scalable/apps/caelum-symbolic.svg",
        ROOT / "public/caelum.svg",
        ROOT / "website/mark.svg",
        ROOT / "website/public/mark.svg",
        ROOT / "website/public/favicon.svg",
    ]
    roots = [ET.parse(path).getroot() for path in paths]
    marks = [root.find(f"{SVG}path") for root in roots]
    assert all(root.get("viewBox") == "0 0 40 40" for root in roots)
    for key in ("d", "stroke-width", "stroke-linecap"):
        assert len({mark.get(key) for mark in marks}) == 1
    assert roots[0].find(f"{SVG}rect").attrib == roots[-1].find(f"{SVG}rect").attrib
    assert all(root.find(f"{SVG}rect") is None for root in roots[1:-1])


def test_platform_icon_formats():
    for size in (32, 128):
        png = (ICONS / f"{size}x{size}.png").read_bytes()
        assert png.startswith(b"\x89PNG\r\n\x1a\n")
        assert struct.unpack_from(">II", png, 16) == (size, size)

    ico = (ICONS / "icon.ico").read_bytes()
    assert struct.unpack_from("<HHH", ico) == (0, 1, 5)
    sizes = set()
    for i in range(5):
        width, height, _, _, planes, depth, length, offset = struct.unpack_from(
            "<BBBBHHII", ico, 6 + i * 16
        )
        assert width == height
        assert (planes, depth) == (1, 32)
        assert offset + length <= len(ico)
        assert struct.unpack_from("<Iii", ico, offset) == (40, width, height * 2)
        sizes.add(width)
    assert sizes == {16, 32, 48, 64, 128}

    tray = (ICONS / "tray.rgba").read_bytes()
    assert len(tray) == 32 * 32 * 4
    alpha = tray[3::4]
    assert alpha[0] == 0 and alpha[-1] == 0
    assert 255 in alpha
