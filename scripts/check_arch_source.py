"""Check a standalone recipe against the reviewed release source before makepkg."""

import argparse
import re
from pathlib import Path


def check(recipe, sha, version):
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError("Expected a full reviewed source SHA")
    expected = {
        "_commit": sha,
        "pkgver": version,
        "url": "'https://github.com/Parth-Jadhav-2004/caelum'",
        "source": '("git+$url.git#commit=$_commit")',
    }
    # Check the recipe's literal assignments without executing shell code.
    assignments = re.findall(
        r"^[ \t]*(_commit|pkgver|url|source)(\+?=.*)$", recipe, re.MULTILINE
    )
    for field, value in expected.items():
        if [rhs for name, rhs in assignments if name == field] != [f"={value}"]:
            raise ValueError(f"Stale Arch recipe {field}")
    # Bash expands both variables when it assigns the source array.
    fields = [name for name, _ in assignments]
    if fields.index("source") < max(fields.index("url"), fields.index("_commit")):
        raise ValueError("Arch recipe source precedes its inputs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sha")
    parser.add_argument("version")
    args = parser.parse_args()
    check(Path("packaging/arch/PKGBUILD").read_text(), args.sha, args.version)
