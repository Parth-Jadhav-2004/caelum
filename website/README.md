# Caelum product page

React, Radix UI and custom CSS, deployed at
https://parth-jadhav-2004.github.io/caelum/ by `.github/workflows/website.yml`.
Use the Node version in `.node-version`. From the repository root run

```sh
npm ci --prefix website
npm run dev --prefix website
```

Build with `npm run build --prefix website`. Vite bundles the verified manifest into the site. Pages publishes only `website/dist`.

## Releases and downloads

`release.json` is the only source of the version, supported distributions, and
package filenames. Pages regenerates it from Latest after verifying `update.json`
with the repository's committed Ed25519 trust policy. Every displayed filename,
size, and SHA-256 digest comes from that authenticated metadata. The Windows
installer and AppImage links appear when their signed release assets are available.
The page highlights the visitor’s OS when detected and keeps the package selector
available for other platforms. Download links remain unavailable if signed
metadata cannot be loaded and verified.

Refresh from GitHub's latest stable release:

```sh
python scripts/update-website-release.py
node --test website/release-check.mjs
uv run pytest tests/test_website_release.py -q
```

The generator reads published assets, verifies signed update metadata with the
same repository-owned trust policy as the app, and accepts packages only when
their exact names, sizes, and hashes are authenticated by that metadata. It also
requires the convenience `SHA256SUMS` list and verifies each package URL with
HTTP HEAD. Missing signed targets and packages returning 404 are omitted; invalid,
expired, mismatched, or untrusted metadata aborts publication. Users compare their
download with the signed hash displayed by the page.

Pages runs this generator before deployment on website changes, a published
release, or an explicit dispatch from successful production publication (needed
because releases created using GITHUB_TOKEN do not trigger release workflows). It checks
out `main` for the site and updates the deployment artifact without committing
back to the repository. The workflow can also be run manually. A generation
failure prevents publication rather than inventing download links.

## Product and design

Edit the page and sample phrases in `app.jsx`, the download dialog in `Download.jsx` and the optional ambient audio and fireflies in `Scene.jsx`. The demo simulates cleanup with fixed examples and never accesses the microphone. Motion starts paused for visitors who prefer reduced motion. Sound starts off.

## Publication and qualification

The selector and no-JavaScript link lead to the published stable release. Pages regenerates its inventory from Latest after publication. Check the deployed version, download buttons and checksums before updating the checked-in manifest.

## Download counts

Run `scripts/download-counts.sh` with GitHub CLI and jq to retrieve GitHub's cumulative installer requests for every published release. The **Installer downloads** workflow saves a daily JSON snapshot and a per-release summary. Counts include repeat downloads and updater requests. Checksums, signatures and provenance files are excluded.

GitHub Pages is the primary deployment. The website has no Vercel visitor analytics integration. Release download totals come from GitHub independently of visits to the site.
