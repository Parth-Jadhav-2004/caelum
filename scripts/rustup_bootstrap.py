#!/usr/bin/env python3
"""Install the reviewed rustup-init artifact used by Linux release builders."""

import hashlib
import os
import platform
import ssl
import subprocess
import tempfile
from pathlib import Path
from urllib.request import urlopen


# Update this versioned artifact and digest together through review.
VERSION = "1.29.0"
TARGET = "x86_64-unknown-linux-gnu"
SHA256 = "4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10"
URL = f"https://static.rust-lang.org/rustup/archive/{VERSION}/{TARGET}/rustup-init"
MAX_SIZE = 64 * 1024 * 1024


def identity():
    return {"version": VERSION, "target": TARGET, "sha256": SHA256}


def download(destination):
    context = ssl.create_default_context()
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    checksum = hashlib.sha256()
    size = 0
    with urlopen(URL, context=context, timeout=60) as response, destination.open("wb") as output:
        while chunk := response.read(1024 * 1024):
            size += len(chunk)
            if size > MAX_SIZE:
                raise ValueError("rustup-init exceeds the reviewed download size limit")
            checksum.update(chunk)
            output.write(chunk)
    if checksum.hexdigest() != SHA256:
        raise ValueError("rustup-init does not match the reviewed SHA-256 digest")


def install():
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise ValueError("The reviewed rustup-init artifact only supports x86_64 Linux builders")
    with tempfile.TemporaryDirectory() as temporary:
        executable = Path(temporary) / "rustup-init"
        download(executable)
        executable.chmod(0o700)
        subprocess.run(
            [str(executable), "-y", "--profile", "minimal", "--default-toolchain", "none"],
            check=True,
            env={**os.environ, "RUSTUP_INIT_SKIP_PATH_CHECK": "yes"},
        )


if __name__ == "__main__":
    install()
