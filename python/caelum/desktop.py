"""Compatibility imports for desktop operations; the desktop runs in GPUI."""
from .desktop_services import *  # noqa: F403


def run(path=None):
    import shutil
    import subprocess

    binary = shutil.which("caelum-desktop")
    if not binary:
        raise RuntimeError("Install the native Caelum desktop first")
    args = [binary, "--config", str(path)] if path else [binary]
    subprocess.run(args, check=True)
