# Caelum product page

Vercel serves the Next.js site at https://caelum.parthjadhav.dev/.
Use the Node version in `.node-version`. From the repository root run

```sh
npm ci --prefix website
npm run dev --prefix website
# Open http://localhost:3000/
```

Build locally with `npm run build --prefix website`.

## Vercel setup

Import the repository with the Next.js preset, root directory `website` and default output directory. Enable **Include files outside the root directory in the Build Step** for the guides, signature verifier and trust files. Leave the build command override off so [vercel.json](vercel.json) refreshes and checks the signed downloads before building.

The [ignored build command](vercel.json) shares [PR routing](../scripts/ci_checks.py). It skips a preview only when a comparison with the last successful deployment shows exclusively known non-site changes. Missing Git history, first builds, empty diffs and production deploy hooks proceed with the build. Keep public docs, release verification inputs and shared assets in the website rules.

Connect the production branch to Vercel for Git deployments. Create a deploy hook for that branch and store its URL in the GitHub Actions repository secret `VERCEL_DEPLOY_HOOK`. The [website workflow](../.github/workflows/website.yml) requests a rebuild on stable releases or manual dispatch. The publish workflow dispatches it explicitly because releases created with the GitHub token do not trigger release events.

## Documentation

Open /docs/ for the user guide. Edit platform and first-run instructions in `guides/`. The [page list](navigation.js) supplies both footer links and documentation navigation. The build renders Markdown with raw HTML disabled, resolves links to other guides locally, and opens external links in new tabs.

## Releases and downloads

`release.json` is the only source of the version, supported distributions, and
package filenames. Vercel regenerates it from Latest after verifying `update.json`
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

## Product and design

Edit the app previews and looping shortcut sequence in `Demo.jsx`, the online and offline model cards and FAQs in `app.jsx`, the download dialog in `Download.jsx` and the river in `Scene.jsx`. The demo shows the meter while the keys are held, hides it on release and then inserts the example in the app field. It never accesses the microphone. Reduced motion shows the finished text.

## Publication and qualification

The selector and no-JavaScript link lead to the published stable release. Vercel regenerates its inventory from Latest after publication. Check the deployed version, download buttons and checksums before updating the checked-in manifest.

## Download counts

Run `scripts/download-counts.sh` with GitHub CLI and jq to retrieve GitHub's cumulative installer requests for every published release. The **Installer downloads** workflow saves a daily JSON snapshot and a per-release summary. Counts include repeat downloads and updater requests. Checksums, signatures and provenance files are excluded.

The website has no Vercel visitor analytics integration. Release download totals come from GitHub independently of visits to the site.

## Publishing the site independently

Keep the existing production branch until a maintainer reviews the branch and deploy hook together. On 2026-12-18 the custom domain resolved to a production deployment from `ci/route-pr-checks` at `76e57d4`. A deployed commit does not establish the configured tracking branch. Check the Production branch in Vercel project settings and the hook target before approving the next deployment.

1. Check the PR preview against its commit. Confirm website-only changes run website tests and build without desktop packaging. Check a README-only and desktop-only PR for skipped previews and inspect mixed changes for all relevant jobs.
2. Test the homepage and guides, keyboard package selection, package link and checksum against GitHub Latest. Check robots.txt and each sitemap URL on the production host. Preview HTML must use the production canonical domain.
3. Promote the approved preview in Vercel for a production rebuild. For identical bytes, stage a production build without assigning domains, test that deployment, then assign production to it. No desktop candidate is needed. Confirm the custom domain points at the approved deployment and repeat the signed-out checks.
4. After a stable publication, confirm the hook rebuilt the approved site source with the new signed version and assets. If a build fails, inspect signature verification before retrying **Refresh product page**. For a site regression, restore the previous known-good production deployment, check its download version, then rebuild the corrected source against Latest.

## Demo assets

The laptop frame is a front render of Ranguel's MacBook Pro PROLED 16inch GLB from the supplied archive in `model/`. The display uses the model wallpaper behind uncropped windows. The front edge uses the supplied front-view reference. The original 3D archive and extracted textures stay local. The site uses only the rendered assets under `public/`. The Slack and Notion examples use fictional XYZ Studio content in `Workspaces.jsx`. The Gmail example uses a local WebP copy of [IxDF's Gmail example](https://ixdf.org/literature/topics/object-oriented-user-interfaces). Keep its field aligned with the compose area. The MacBook is illustrative. Caelum runs on Windows and Linux.
