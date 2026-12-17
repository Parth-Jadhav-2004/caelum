# Caelum product page

Next.js, Radix UI and custom CSS, deployed at
https://parth-jadhav-2004.github.io/caelum/ by `.github/workflows/website.yml`.
Use the Node version in `.node-version`. From the repository root run

```sh
npm ci --prefix website
npm run dev --prefix website
# Open http://localhost:3000/caelum
```

Build with `npm run build --prefix website`. Next.js statically exports the verified manifest into the site. Pages publishes only `website/dist`.

## Documentation

Open /caelum/docs/ for the user guide. Edit platform and first-run instructions in `guides/`. The [page list](navigation.js) supplies both footer links and documentation navigation. The build renders Markdown with raw HTML disabled, resolves links to other guides locally, and opens external links in new tabs. Keep the website workflow's path filters in sync with source files outside this directory.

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

Edit the app previews and looping shortcut sequence in `Demo.jsx`, the online and offline model cards and FAQs in `app.jsx`, the download dialog in `Download.jsx` and the river in `Scene.jsx`. The demo shows the meter while the keys are held, hides it on release and then inserts the example in the app field. It never accesses the microphone. Reduced motion shows the finished text.

## Publication and qualification

The selector and no-JavaScript link lead to the published stable release. Pages regenerates its inventory from Latest after publication. Check the deployed version, download buttons and checksums before updating the checked-in manifest.

## Download counts

Run `scripts/download-counts.sh` with GitHub CLI and jq to retrieve GitHub's cumulative installer requests for every published release. The **Installer downloads** workflow saves a daily JSON snapshot and a per-release summary. Counts include repeat downloads and updater requests. Checksums, signatures and provenance files are excluded.

GitHub Pages is the primary deployment. The website has no Vercel visitor analytics integration. Release download totals come from GitHub independently of visits to the site.

## Demo assets

The laptop frame is a front render of Ranguel's MacBook Pro PROLED 16inch GLB from the supplied archive in `model/`. The display uses the model wallpaper behind uncropped windows. The front edge uses the supplied front-view reference. The original 3D archive and extracted textures stay local. The site uses only the rendered assets under `public/`. The Slack and Notion examples use fictional XYZ Studio content in `Workspaces.jsx`. The Gmail example uses a local WebP copy of [IxDF's Gmail example](https://ixdf.org/literature/topics/object-oriented-user-interfaces). Keep its field aligned with the compose area. The MacBook is illustrative. Caelum runs on Windows and Linux.
