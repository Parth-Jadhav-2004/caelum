"""Check a standalone recipe against the reviewed release source before makepkg."""

import argparse
import re
from pathlib import Path


def check(recipe, sha, version):
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError("Expected a full reviewed source SHA")
    for field, expected in (("_commit", sha), ("pkgver", version)):
        if re.findall(rf"^{field}=(.*)$", recipe, re.MULTILINE) != [expected]:
            raise ValueError(f"Stale Arch recipe {field}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sha")
    parser.add_argument("version")
    args = parser.parse_args()
    check(Path("packaging/arch/PKGBUILD").read_text(), args.sha, args.version)
