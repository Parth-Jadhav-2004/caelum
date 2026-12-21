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

Before connecting a branch or creating a deploy hook, follow the [production decision and refresh checks](#publishing-the-site-independently) below.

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
uv run --locked --extra dev python scripts/update-website-release.py
node --test website/release-check.mjs
uv run --locked --extra dev pytest tests/test_website_release.py -q
```

The generator reads published assets, verifies signed update metadata with the
same repository-owned trust policy as the app, and accepts packages only when
their exact names, sizes, and hashes are authenticated by that metadata. It also
requires the convenience `SHA256SUMS` list and verifies each package URL with
HTTP HEAD. Missing signed targets and packages returning 404 are omitted; invalid,
expired, mismatched, or untrusted metadata aborts publication. Keep hashes in the build inventory and out of the public interface.

## Product and design

Edit the app previews and looping shortcut sequence in `Demo.jsx`, the online and offline model cards and FAQs in `app.jsx`, direct downloads and fallback package links in `Download.jsx` and the river in `Scene.jsx`. The demo shows the meter while the keys are held, hides it on release and then inserts the example in the app field. It never accesses the microphone. Reduced motion shows the finished text.

## Publication and qualification

The selector and no-JavaScript link lead to the published stable release. Vercel regenerates its inventory from Latest after publication. Check the deployed version, download buttons and checksums before updating the checked-in manifest.

## Download counts

Run `scripts/download-counts.sh` with GitHub CLI and jq to retrieve GitHub's cumulative installer requests for every published release. The **Installer downloads** workflow saves a daily JSON snapshot and a per-release summary. Counts include repeat downloads and updater requests. Checksums, signatures and provenance files are excluded.

The website has no Vercel visitor analytics integration. Release download totals come from GitHub independently of visits to the site.

## Publishing the site independently

**Hold production changes until a maintainer approves the source branch and refresh hook together.** Record the Production branch in Vercel, the branch on the deploy hook and the deployment ID and commit serving the custom domain. Check that the branch still exists on GitHub. A preview promotion can leave the hook pointing at different source. Resolve any mismatch before the next refresh or it could undo the promotion.

On 2026-12-21 the public domain served `76e57d4` from `ci/route-pr-checks`. That branch was absent from GitHub. The deployment record alone cannot confirm the Production branch. Home and /docs/ returned 200, but /robots.txt and /sitemap.xml returned 404.

### Check and publish a site change

1. Match the PR head SHA to the Vercel deployment. Check the GitHub job results separately. Website and public guide changes should build without desktop packaging. For README-only and desktop-only changes, inspect the ignored build log and the previous successful deployment on that branch. A first preview can build. Check a subsequent change with a known comparison commit for a skip. For mixed changes, check every affected job.
2. On the preview, open Home and the guides, check production canonical URLs and follow each sitemap path on the preview host. Test keyboard navigation of fallback package links. Compare each download link and SHA-256 with the [verified inventory](#releases-and-downloads). To leave the checkout unchanged, append `--output <temporary-file>` to the generator command. The site bundles the inventory into JavaScript. There is no public /release.json endpoint.
3. Record the previous good production deployment ID. Promote the approved preview for a production rebuild. If identical bytes are required, stage a production build without assigning domains, test it and assign production to that deployment. Neither path needs a desktop candidate.
4. Confirm the public alias resolves to the approved production deployment and commit. Repeat the checks signed out on the custom domain. Verify /robots.txt advertises the production sitemap and every sitemap URL responds successfully.

### Verify the stable refresh

The [publisher](../.github/workflows/publish.yml) dispatches [website.yml](../.github/workflows/website.yml) on `main` because publication with the GitHub token does not trigger a release event. Check the workflow **on that ref** before relying on it. On 2026-12-21 `main` at `e46127c` still deployed GitHub Pages, while `dev` contained **Refresh product page**. GitHub listed no repository secrets. A manual run on `dev` would leave the publisher's dispatch path untested.

- Before stable publication, confirm `main` contains the Vercel workflow and the repository secret `VERCEL_DEPLOY_HOOK` holds the approved branch's hook URL. Keep the URL out of logs and release records.
- After publication, record the stable tag, refresh run and resulting Vercel production deployment. A successful POST only confirms the request. Check that Vercel built the approved commit, verified the new version and package count, and assigned the custom domain. Repeat the public download checks against freshly generated metadata.
- If the inventory stays stale, inspect the dispatch ref, hook target, build log and signature verification before retrying **Refresh product page**. For a site regression, restore the previous good deployment, check which stable version it serves and rebuild corrected source against Latest.

## Demo assets

The laptop frame is a front render of Ranguel's MacBook Pro PROLED 16inch GLB from the supplied archive in `model/`. The display uses the model wallpaper behind uncropped windows. The front edge uses the supplied front-view reference. The original 3D archive and extracted textures stay local. The site uses only the rendered assets under `public/`. The Slack and Notion examples use fictional XYZ Studio content in `Workspaces.jsx`. The Gmail example uses a local WebP copy of [IxDF's Gmail example](https://ixdf.org/literature/topics/object-oriented-user-interfaces). Keep its field aligned with the compose area. The MacBook is illustrative. Caelum runs on Windows and Linux.
