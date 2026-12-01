#!/usr/bin/env bash
# Use GitHub's public release-asset counters. No desktop or browser events.
set -euo pipefail
gh api --paginate --slurp 'repos/Parth-Jadhav-2004/caelum/releases?per_page=100' |
  jq '
    [ .[][] | select(.draft == false)
      | {tag: .tag_name, channel: (if .prerelease then "testing" else "stable" end),
         downloads: ([.assets[] | select(.name | test("^caelum[-_].*\\.(exe|deb|rpm|pkg\\.tar\\.zst|AppImage)$")) | .download_count] | add // 0)} ]
    | {as_of: (now | todateiso8601), total: (map(.downloads) | add // 0), releases: .}
  '
