#!/usr/bin/env bash
# Fixed upstream release and checksum, updated through a reviewed PR.
set -euo pipefail
workflow_tools=$(mktemp -d)
trap 'rm -rf "$workflow_tools"' EXIT
case "$(uname -s)" in
  MINGW64_NT*|MSYS_NT*)
    archive=actionlint_1.7.12_windows_amd64.zip
    checksum=6e7241b51e6817ea6a047693d8e6fed13b31819c9a0dd6c5a726e1592d22f6e9
    binary=actionlint.exe
    ;;
  *)
    archive=actionlint_1.7.12_linux_amd64.tar.gz
    checksum=8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8
    binary=actionlint
    ;;
esac
curl --proto '=https' --tlsv1.2 -fsSL \
  "https://github.com/rhysd/actionlint/releases/download/v1.7.12/$archive" \
  -o "$workflow_tools/$archive"
printf '%s  %s\n' "$checksum" "$workflow_tools/$archive" | sha256sum -c -
if [[ "$binary" == actionlint.exe ]]; then
  # The Windows SDK image has bsdtar with ZIP support. Git Bash has GNU tar.
  "$(cygpath -u "$WINDIR")/System32/tar.exe" -xf "$workflow_tools/$archive" -C "$workflow_tools" "$binary"
else
  tar -xzf "$workflow_tools/$archive" -C "$workflow_tools" "$binary"
fi
"$workflow_tools/$binary" -shellcheck= -pyflakes= .github/workflows/*.yml
