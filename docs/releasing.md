# Building and promoting Caelum releases

Windows installers currently have no Authenticode signature. See the proposed [Code signing policy](code-signing.md) for SignPath prerequisites. The [update signatures](updates.md) authenticate release metadata separately.

## Branches and release channels

Develop on short-lived branches and integrate through pull requests to `dev`. Keep `main` stable. Before building an RC, reconcile any changes from `main` into `dev` so promotion preserves the tested tree.

| Channel | GitHub release | Installation |
| --- | --- | --- |
| Nightly (testing) | Prerelease such as `v0.5.0-rc.1`, then `v0.5.0-rc.2` | Signed in-app update for opted-in native packages, or manual download |
| Stable | Latest, such as `v0.5.0` | Native package or signed stable updater |

Both channels use the same candidate package bytes. Development builds are Actions artifacts. The `testing` and `release` GitHub Environments control publication permissions. The `testing` environment accepts deployments from `dev` and `main`. The `release` environment accepts only `main` and holds the production signing secrets and approval. Nightly uses its own Ed25519 key. Configure the public repository variable and protected testing secret before building the first channel-aware release. See [updater key provisioning](updates.md#maintainer-bootstrap-required-before-publishing).

## Build once

1. Set the package version in pyproject.toml, native/Cargo.toml, their lockfiles and the Arch recipe. After finalizing the reviewed release source, set `_commit` in the Arch recipe to that source's full commit ID; the recipe deliberately follows in a later commit so its source pin cannot be self-referential. Add a `## X.Y.Z` section to CHANGELOG.md describing changes since the previous stable. Both release bodies use this section.
2. Open **Actions → Desktop candidate → Run workflow → dev** on the exact commit intended for Testing. Routine pushes and merges do not create candidates. For validation without release artifacts, use **Actions → Checks → Run workflow**. Inspect the seven downloads and smoke evidence. Record the successful run ID, attempt and full source SHA. A manual dispatch on a topic branch can exercise all seven package builds. Publication accepts only eligible builds from dev or main. The candidate is eligible for seven days. Actions retains its artifacts for fourteen.
3. Read `rc_number` from the assembled `candidate.json`. At build time the workflow chooses the next number above the existing RC tags for this base version, starting at 1. Candidate provenance records the RC number, run and attempt. The update-enabled executables embed the build ID. Two unpublished builds can have the same number. Publish one, then build a fresh candidate for the next number. A different build cannot replace an existing RC tag.

## Publish a selected RC

Before publishing each RC, complete this checklist on the development machine.

- [ ] Measure and record the combined size of local build outputs in the release notes or handoff. Count `native/target` (including `target/engine`), separate build folders in other Caelum worktrees and temporary checkouts, and packages in `dist/native` or download folders. Count each folder once.
- [ ] If the total exceeds 25 GB, review the largest folders and remove obsolete test builds and duplicate packages. Keep the current RC installer if needed, along with active build outputs, toolchains, and all app profiles, speech models, and backups. Measure again after cleanup. Treat 25 GB as a review threshold.
- [ ] Check for temporary worktrees whose commits are merged into `dev`. Remove them only after checking for tracked changes, untracked files, and ignored assets worth keeping.

Reuse the normal Cargo target directory for routine desktop builds and the documented `target/engine` directory for the packager. Delete one-off target directories after their tests are complete.

Dispatch from the branch whose current tree matches the candidate. For example, after reviewing run `$RUN` and selecting RC number `$RC`:

```sh
gh workflow run publish.yml --ref dev -f channel=testing -f candidate_run_id="$RUN" -f rc_number="$RC" -f desktop_qualified=false
```

Use `--ref main` for a candidate on `main`. The publisher checks the run, attempt, tree, hashes and locks, then signs `update.json` for the exact RC tag and attaches its detached signature, the packages, `SHA256SUMS` and `provenance.zip`. The archive contains `candidate.json`, five Linux build records with the authenticated rustup-init identity and the installed Windows runtime’s build identity. The signed manifest authenticates five Linux package targets, the Windows x64 installer and the manual AppImage. For manual acceptance, compare package hashes with the verified signed manifest. `SHA256SUMS` provides a convenience check for transfers. Back up settings and history or use a disposable profile. Include the tag, run, attempt, SHA, filename and hash with a bug report.

## Promote the accepted bytes to Stable

Complete [desktop acceptance](acceptance.md) on the selected RC. Save the results in `qualification.json` using the structure below. All values in this example are illustrative.

```json
{
  "tag": "v0.5.9-rc.1",
  "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "run_id": "123456789",
  "run_attempt": "2",
  "packages": {
    "caelum-0.5.9-1-x86_64.pkg.tar.zst": "1111111111111111111111111111111111111111111111111111111111111111",
    "caelum-0.5.9-1.fedora43.x86_64.rpm": "2222222222222222222222222222222222222222222222222222222222222222",
    "caelum-0.5.9-x64-setup.exe": "3333333333333333333333333333333333333333333333333333333333333333",
    "caelum-0.5.9-x86_64.AppImage": "4444444444444444444444444444444444444444444444444444444444444444",
    "caelum_0.5.9-1_debian-12_amd64.deb": "5555555555555555555555555555555555555555555555555555555555555555",
    "caelum_0.5.9-1_ubuntu-24.04_amd64.deb": "6666666666666666666666666666666666666666666666666666666666666666",
    "caelum_0.5.9-1_ubuntu-26.04_amd64.deb": "7777777777777777777777777777777777777777777777777777777777777777"
  },
  "windows": "Windows 11 x64 upgrade and rollback passed (acceptance log W1).",
  "linux": "Ubuntu 24.04 Wayland upgrade and rollback passed (acceptance log L1).",
  "limitations": "Legacy Windows console focus return remains unsupported."
}
```

Use the published Testing tag and copy `sha`, `run_id` and `run_attempt` from the reviewed `candidate.json` as strings. For each entry in `files` except those starting with `build-info-`, map the exact filename to its `sha256` in `packages`. Record actual sessions, outcomes and evidence links in `windows` and `linux`. List remaining gaps in `limitations` or write `none` if there are no known limitations.

The publisher verifies the candidate identity and package hashes. The production environment reviewer must compare the record with the acceptance log and reject incomplete or failed qualification. A change to the candidate bytes requires a new RC.

Open a release PR from the repository's `dev` branch to `main`. The `promotion-route` check verifies that a published, numbered RC for this version points to the exact PR head and that the proposed merge has the same tree. If the PR was opened before Testing publication, rerun the failed job once the RC is public. Keep unrelated work off `dev` until promotion finishes.

After desktop acceptance and all required checks pass, use **Create a merge commit**. Fetch `main` and compare `git rev-parse 'origin/main^{tree}'` with `git rev-parse "$CANDIDATE_SHA^{tree}"`; the trees must match even though the merge commit has a different SHA. Dispatch from `main` with the original candidate run and RC number. The publisher tags the candidate SHA, not the merge commit.

```sh
gh workflow run publish.yml --ref main -f channel=production -f candidate_run_id="$RUN" -f rc_number="$RC" -f desktop_qualified=true \
  -f qualification="$(cat qualification.json)"
```

The release job downloads the candidate, reconstructs its RC manifest, verifies the Nightly signature and compares every public RC asset with the tested candidate. It then signs a stable manifest for the same package bytes with the production key. Only this job can mark the stable tag Latest. The stable updater reads signed metadata from Latest. The website workflow calls the Vercel deploy hook after publication. Vercel regenerates the verified download inventory during the build. See [website setup](../website/README.md).

## Interrupted releases and recovery

Retry the same dispatch with the same run, attempt and RC number. Publication resumes a matching draft and checks an already-published release. Existing uploads must match exactly. For an incomplete draft upload, inspect the failed asset before removing it in GitHub. Rebuilding or rerunning the build can produce different bytes and requires a fresh RC number and acceptance.

Signing uses the candidate creation time. An expired candidate needs a fresh build, even if Actions still retains the artifact. A tag alone is insufficient evidence of publication. Keep older stable assets available for explicit, maintainer-guided recovery after checking data compatibility.

## Signing key rotation

`native/assets/update-trust.json` is an installed, package-owned trust policy.
It supports up to four Ed25519 public keys, SHA-256 DER fingerprints, activation
and expiry timestamps, and explicit revocation. A missing policy preserves the
old pinned-key behavior; a present malformed or inactive policy fails closed.
No user/XDG file or downloaded public key can expand this trust.

Normal releases still sign with the original key. To prepare a rotation:

1. Generate/protect a replacement private key outside this repository. Keep its
   private value out of logs and source. Add only its public PEM to the policy:

   ```sh
   python3 scripts/manage_update_keys.py add /path/to/new-public.pem \
     --not-before <unix-time> --not-after <unix-time>
   ```

2. Ship a bridge package containing both public keys. Review the policy diff and
   validity window, build a new candidate, and sign this bridge with the existing
   release key. No production key was rotated by this refactor.
3. For subsequent releases, put the new primary private key in
   `CAELUM_UPDATE_SIGNING_KEY` and retain the original key in the optional
   `CAELUM_LEGACY_UPDATE_SIGNING_KEY` release-environment secret. The publisher
   emits a bounded `update-signatures.json` bundle plus the original 64-byte
   `update.json.sig`. Older clients continue verifying the original signature;
   newer clients select a signature matching an active installed key. Clients
   skipping the bridge can still verify/install the dual-signed package.
4. To revoke a key for newer clients, use
   `python3 scripts/manage_update_keys.py revoke <fingerprint>` and ship the
   reviewed policy in a package authenticated by another active key. The helper
   refuses to remove the last active key. It never edits an installed user's policy.

New manifests keep schema 1 and the same package hashes/90-day expiry. Staged
multi-signature bundles are reverified by the privileged installer against the
installed policy before invoking a package manager. Rotation without the original
compatibility signing key is refused by the publisher, rather than silently
breaking old updaters. Tests include the frozen v0.4.0 verifier.

If a key is compromised, disable promotion, revoke its CI secret and distribute
an incident notice and trusted recovery package. Old clients that only know that
compromised key require a trusted out-of-band update; dual signing cannot undo
trust already granted to a compromised key. Do not claim otherwise.

## Local verification

```sh
node --test website/release-check.mjs
uv sync --locked --extra dev
uv run ruff check tests scripts
uv run pytest -q
bash scripts/check-workflows.sh
cd native
cargo run --locked --target-dir target/engine --no-default-features --features package --bin caelum-package -- --check
```

Run the package builder in the target distro for other packages. Never infer
all-distro qualification from a local Arch build. `tests/test_release_pipeline.py`
exercises checksum/origin/expiry checks and interrupted/immutable publication with
an in-memory GitHub implementation and temporary signing keys; it never publishes.

## Standalone Arch source build

After release source review, use a recipe-only follow-up commit to set `_commit` to the exact candidate source SHA and `pkgver` to its stable version. Never pin the follow-up itself. Before using the recipe, run `python scripts/check_arch_source.py "$CANDIDATE_SHA" "$VERSION"` from the repository root with the reviewed values. Stop on mismatch. Build in a clean Arch chroot, verify the checked-out SHA and package version, then launch with a temporary profile and check the catalog, Models and History Copy. Record the local build hash separately from the signed GitHub package.
