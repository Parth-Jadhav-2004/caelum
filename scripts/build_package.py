#!/usr/bin/env python3
"""Build native Linux packages with locked, target-specific Python dependencies.

Run on Linux with uv; RPM additionally needs rpmbuild. No credentials, local
configuration, transcripts, virtualenv, or git metadata enter the payload.
"""

import argparse
import gzip
import io
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path

from candidate_identity import candidate_fields

ROOT = Path(__file__).resolve().parents[1]
TARGETS = {
    "ubuntu-24.04": ("deb", "3.12"),
    "debian-12": ("deb", "3.11"),
    "ubuntu-26.04": ("deb", "3.14"),
    "arch": ("arch", "3.14"),
    "fedora-43": ("rpm", "3.14"),
}
EXTRA_TARGETS = {"appimage": ("appimage", "3.14")}
LOCAL_RUNTIME_BUDGET = 50_000_000


def requirements_command(destination):
    return (
        "uv", "export", "--locked", "--extra", "local", "--no-dev",
        "--no-emit-project", "--no-editable", "--format", "requirements-txt",
        "--output-file", destination,
    )


def check_local_runtime(library):
    directories = [library / name for name in ("sherpa_onnx", "sherpa_onnx_core")]
    if not (library / "sherpa_onnx").is_dir():
        raise RuntimeError("The local speech runtime was not vendored")
    size = sum(path.stat().st_size for folder in directories for path in folder.rglob("*")
               if path.is_file())
    if size > LOCAL_RUNTIME_BUDGET:
        raise RuntimeError("The local speech runtime exceeds the 50 MB package growth budget")
    return size


def run(*args, **kwargs):
    subprocess.run(list(map(str, args)), check=True, cwd=ROOT, **kwargs)


def archive(directory, epoch):
    output = io.BytesIO()
    with tarfile.open(fileobj=output, mode="w", format=tarfile.GNU_FORMAT) as tar:
        for path in sorted(directory.rglob("*")):
            info = tar.gettarinfo(path, arcname=str(path.relative_to(directory)))
            info.uid = info.gid = 0
            info.uname = info.gname = "root"
            info.mtime = epoch
            if path.is_file():
                with path.open("rb") as source:
                    tar.addfile(info, source)
            else:
                tar.addfile(info)
    return output.getvalue()


def ar_member(name, data, epoch):
    header = f"{name + '/':<16}{epoch:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n"
    return header.encode("ascii") + data + (b"\n" if len(data) % 2 else b"")


def write(path, text, executable=False):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    path.chmod(0o755 if executable else 0o644)


def build(target, output, epoch):
    kind, python = (TARGETS | EXTRA_TARGETS)[target]
    version = tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]["version"]
    upper = f"3.{int(python.split('.')[1]) + 1}"
    run("python3", ROOT / "scripts/dev-sidecar.py")
    run("npm", "ci")
    run("npm", "run", "tauri", "build", "--", "--no-bundle")
    with tempfile.TemporaryDirectory(prefix="caelum-package-") as directory:
        work = Path(directory)
        stage = work / "stage"
        library = stage / "opt/caelum/lib"
        requirements = work / "requirements.txt"
        run(*requirements_command(requirements), stdout=subprocess.DEVNULL)
        run(
            "uv",
            "pip",
            "install",
            "--target",
            library,
            "--python-version",
            python,
            "--python-platform",
            "x86_64-manylinux_2_28",
            "--only-binary",
            ":all:",
            "--require-hashes",
            "-r",
            requirements,
        )
        local_bytes = check_local_runtime(library)
        shutil.copytree(
            ROOT / "python/caelum", library / "caelum", ignore=shutil.ignore_patterns("__pycache__")
        )
        shutil.copy2(ROOT / "config.example.toml", library / "caelum/config.example.toml")
        write(
            library / "caelum/release.json",
            json.dumps({
                **candidate_fields(),
                "version": version, "target": target, "python": python,
                "source": subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True,
                ).strip(),
                "source_date": int(subprocess.check_output(
                    ["git", "log", "-1", "--format=%ct"], cwd=ROOT, text=True,
                ).strip()),
            }),
        )
        # Avoid metadata paths referring to the build machine.
        for bytecode in library.rglob("__pycache__"):
            shutil.rmtree(bytecode)
        write(
            stage / "usr/bin/caelum",
            """#!/bin/sh
set -eu
credential_file="${XDG_CONFIG_HOME:-$HOME/.config}/caelum/environment"
if [ -f "$credential_file" ]; then
    set -a
    . "$credential_file"
    set +a
fi
export PYTHONPATH=/opt/caelum/lib
exec /usr/bin/python3 -m caelum.cli "$@"
""",
            executable=True,
        )
        for name, source in (
            ("caelum-desktop", ROOT / "src-tauri/target/release/caelum-desktop"),
            ("caelum-engine", next((ROOT / "src-tauri/binaries").glob("caelum-engine-*"))),
        ):
            destination = stage / "usr/bin" / name
            shutil.copy2(source, destination)
            destination.chmod(0o755)
        applications = stage / "usr/share/applications"
        applications.mkdir(parents=True)
        shutil.copy2(
            ROOT / "packaging/io.caelum.Dictation.desktop",
            applications / "io.caelum.Dictation.desktop",
        )
        icons = stage / "usr/share/icons/hicolor/scalable/apps"
        icons.mkdir(parents=True)
        for source in (ROOT / "python/caelum/icons/hicolor/scalable/apps").glob("*.svg"):
            shutil.copy2(source, icons / source.name)
        docs = stage / "usr/share/doc/caelum"
        docs.mkdir(parents=True)
        for source in (
            ROOT / "README.md",
            ROOT / "docs/linux.md",
            ROOT / "docs/nvidia.md",
            ROOT / "docs/privacy.md",
            ROOT / "THIRD_PARTY_NOTICES.md",
            ROOT / "LICENSE",
        ):
            shutil.copy2(source, docs / source.name)
        licenses = stage / "usr/share/licenses/caelum"
        licenses.mkdir(parents=True)
        shutil.copy2(ROOT / "LICENSE", licenses / "LICENSE")
        from collect_licenses import collect

        collect(ROOT, licenses / "third-party")
        (docs / "copyright").write_text(
            (ROOT / "LICENSE").read_text()
            + "\n"
            + (ROOT / "THIRD_PARTY_NOTICES.md").read_text()
            + "\nDependency license texts: /usr/share/licenses/caelum/third-party/\n"
            + "Vendored Python license metadata: /opt/caelum/lib/*.dist-info/\n"
        )
        write(
            docs / "build-info.txt",
            f"Caelum {version}\nTarget: {target}\nPython: {python}\n"
            "Python dependencies: uv.lock, vendored with their upstream license metadata.\n"
            "This package does not configure credentials, autostart, or desktop shortcuts.\n",
        )
        with (docs / "build-info.txt").open("a") as info:
            info.write(f"Local runtime: {local_bytes} bytes (budget {LOCAL_RUNTIME_BUDGET}).\n")
        from scan_privacy import check

        check(stage.rglob("*"))
        output.mkdir(parents=True, exist_ok=True)
        if kind == "deb":
            control = work / "control"
            write(
                control / "control",
                f"""Package: caelum
Version: {version}-1
Section: sound
Priority: optional
Architecture: amd64
Maintainer: Parth Jadhav <Parth-Jadhav-2004@users.noreply.github.com>
Depends: libwebkit2gtk-4.1-0, libayatana-appindicator3-1, python3 (>= {python}), python3 (<< {upper}), python3-gi, python3-gi-cairo, python3-cairo, gir1.2-gtk-4.0, libportaudio2, pulseaudio-utils, libnotify-bin, libglib2.0-bin, libsecret-tools, wl-clipboard, xclip, xdotool, x11-utils, systemd, openssl, pkexec
Installed-Size: {sum(p.stat().st_size for p in stage.rglob("*") if p.is_file()) // 1024}
Homepage: https://github.com/Parth-Jadhav-2004/caelum
Description: Local or online dictation with optional local history
 Choose downloaded offline models or an online transcription provider.
 Local transcript history is optional; clipboard managers and exports keep copies.
 GNOME/KDE/X11 use explicit copy; native Hyprland integration is optional.
""",
            )
            destination = output / f"caelum_{version}-1_{target}_amd64.deb"
            destination.write_bytes(
                b"!<arch>\n"
                + b"".join(
                    ar_member(name, data, epoch)
                    for name, data in (
                        ("debian-binary", b"2.0\n"),
                        ("control.tar.gz", gzip.compress(archive(control, epoch), mtime=0)),
                        ("data.tar.gz", gzip.compress(archive(stage, epoch), mtime=0)),
                    )
                )
            )
        elif kind == "arch":
            write(
                stage / ".PKGINFO",
                f"""pkgname = caelum
pkgbase = caelum
pkgver = {version}-1
pkgdesc = Local or online dictation with optional local history
url = https://github.com/Parth-Jadhav-2004/caelum
builddate = {epoch}
packager = Caelum release build
size = {sum(p.stat().st_size for p in stage.rglob("*") if p.is_file())}
arch = x86_64
license = MIT
depend = webkit2gtk-4.1
depend = libappindicator-gtk3
depend = python>={python}
depend = python<{upper}
depend = python-gobject
depend = python-cairo
depend = gtk4
depend = portaudio
depend = libpulse
depend = libnotify
depend = libsecret
depend = wl-clipboard
depend = xclip
depend = xdotool
depend = xorg-xprop
depend = glib2
depend = systemd
depend = openssl
depend = polkit
optdepend = gtk4-layer-shell: Hyprland recording overlay
optdepend = wl-clipboard: Hyprland automatic paste
""",
            )
            destination = output / f"caelum-{version}-1-x86_64.pkg.tar.zst"
            raw = work / "package.tar"
            raw.write_bytes(archive(stage, epoch))
            run("zstd", "-q", "-f", "-19", raw, "-o", destination)
        elif kind == "appimage":
            # Build on the declared Python/ABI target, like native packages.
            # GTK/WebKit libraries are deployed by linuxdeploy's GTK plugin;
            # system Python 3.14 and optional GTK4/GI remain documented prerequisites.
            for tool in ("linuxdeploy", "appimagetool"):
                if not shutil.which(tool):
                    raise RuntimeError(f"Install {tool} in the AppImage build environment")
            write(stage / "AppRun", """#!/bin/sh
set -eu
APPDIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
export APPDIR
export PYTHONPATH="$APPDIR/opt/caelum/lib"
/usr/bin/python3 -c 'import sys; sys.exit(0 if sys.version_info[:2] == (3, 14) else "Caelum AppImage requires system Python 3.14")'
exec "$APPDIR/usr/bin/caelum-desktop" "$@"
""", executable=True)
            write(stage / "usr/bin/caelum", """#!/bin/sh
set -eu
engine_dir="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
export PYTHONPATH="$engine_dir/../../opt/caelum/lib"
exec /usr/bin/python3 -m caelum.cli "$@"
""", executable=True)
            run("linuxdeploy", "--appdir", stage,
                "--executable", stage / "usr/bin/caelum-desktop",
                "--desktop-file", applications / "io.caelum.Dictation.desktop",
                "--icon-file", icons / "caelum.svg", "--plugin", "gtk",
                env={**os.environ, "DEPLOY_GTK_VERSION": "3", "APPIMAGE_EXTRACT_AND_RUN": "1"})
            destination = output / f"caelum-{version}-x86_64.AppImage"
            run("appimagetool", stage, destination,
                env={**os.environ, "ARCH": "x86_64", "APPIMAGE_EXTRACT_AND_RUN": "1"})
        else:
            rpmroot = work / "rpm"
            for folder in ("BUILD", "BUILDROOT", "RPMS", "SOURCES", "SPECS", "SRPMS"):
                (rpmroot / folder).mkdir(parents=True)
            spec = rpmroot / "SPECS/caelum.spec"
            write(
                spec,
                f"""Name: caelum
Version: {version}
Release: 1
Summary: Local or online dictation with optional local history
License: MIT
URL: https://github.com/Parth-Jadhav-2004/caelum
BuildArch: x86_64
AutoReqProv: no
Requires: webkit2gtk4.1, libappindicator-gtk3, python3 >= {python}, python3 < {upper}, python3-gobject, python3-cairo, gobject-introspection, gtk4, portaudio, pulseaudio-utils, libnotify, libsecret, wl-clipboard, xclip, xdotool, xprop, glib2, systemd, openssl, polkit
%description
Choose downloaded offline models or an online transcription provider.
Refinement is optional. Clipboard managers and exports keep independent copies.
GNOME and KDE use accessibility for text insertion. Hyprland supports window-addressed paste.
%install
mkdir -p %{{buildroot}}
cp -a {stage}/. %{{buildroot}}/
%files
/opt/caelum
/usr/bin/caelum
/usr/bin/caelum-desktop
/usr/bin/caelum-engine
/usr/share/applications/io.caelum.Dictation.desktop
/usr/share/icons/hicolor/scalable/apps/caelum.svg
/usr/share/icons/hicolor/scalable/apps/caelum-symbolic.svg
/usr/share/doc/caelum
%license /usr/share/licenses/caelum
""",
            )
            run(
                "rpmbuild",
                "--define",
                f"_topdir {rpmroot}",
                "--define",
                "_build_id_links none",
                "--define",
                "__os_install_post %{nil}",
                "-bb",
                spec,
            )
            destination = output / f"caelum-{version}-1.fedora43.x86_64.rpm"
            shutil.copy2(next((rpmroot / "RPMS").rglob("*.rpm")), destination)
        print(destination)
        return destination


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS | EXTRA_TARGETS)
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    args = parser.parse_args()
    epoch_value = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch_value is None:
        epoch_value = subprocess.check_output(
            ["git", "log", "-1", "--format=%ct"], cwd=ROOT, text=True
        ).strip()
    epoch = int(epoch_value)
    build(args.target, args.output.resolve(), epoch)
