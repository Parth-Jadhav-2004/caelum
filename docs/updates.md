# Signed releases and in-app updates

## User experience

Open **Settings → System → Update channel** on an official native package.
**Stable** is the default for new and existing profiles. It checks GitHub Latest
for a signed stable release. Choose **Nightly** to include published, signed
release candidates. The preference is saved as `desktop.update_channel` in TOML.

Nightly checks the latest stable tag and up to 100 published release records.
It compares major, minor, patch and RC numbers numerically. For example,
`0.6.0-rc.10` follows `0.6.0-rc.2`, and `0.6.0` supersedes both. Older unsigned
testing releases and Actions artifacts are ineligible. If a signed manifest
omits your target, the check looks for the next eligible release. AppImage,
source and unsupported installations continue to use their original install method.

Stable promotion reuses the accepted RC package bytes. If you already run that
exact build, a check confirms you have the published Stable build. If another
RC was promoted, Caelum offers the stable package for your target. Switching
channels clears the previous offer and any verified download from the other
channel, then checks immediately even if launch checks are off. From Nightly,
you can confirm a switch to the latest signed Stable package even when its
version is lower. Caelum never installs this older version automatically.
Select Nightly again to review and install a newer published candidate.

**Check updates** and **Check updates when Caelum opens** use the saved channel.
When a check finds a newer release, the app shows **New update available** with its
version. **Review update** opens Settings → System with that version selected.
You can dismiss the toast and return to the update controls later in the session.
Turning off launch checks and automatic installation leaves manual checks available.
Manual checks and channel changes refresh availability. The sidebar download icon
can stage a verified package without installing it.

### Windows

With launch checks enabled, Caelum checks again every six hours. On Stable it
downloads newer signed packages in the background. Choose **Update & restart**
in the ready notification, or review the update in **Settings → System**.
Automatic installation is opt-in and only runs on idle startup. Nightly and
switches to older Stable versions always require confirmation.

Caelum reserves the dictation session, verifies the signed manifest, length
and SHA-256 again and starts the per-user installer with `/S`. Setup waits
up to one minute for Caelum to exit and requires exclusive access to the
session lock before replacing files. It restarts the app after success with
the same settings file, including a relative `--config FILE` resolved from
the original working directory.
A fresh installation defaults to `%LOCALAPPDATA%\Programs\Caelum`. Updates
stay in the registered user directory. For a machine-wide installation, have
its administrator remove the old program first, keeping your profile, then
use the per-user installer. Caelum never requests elevation or bypasses
SmartScreen. Windows may warn or block unsigned executables.

If setup fails or is cancelled, reopen Caelum and retry from Settings. The
attempt marker prevents repeated automatic launches. A valid package in
`%LOCALAPPDATA%\Caelum\updates\pending` can be reused offline. On the next
launch Caelum checks the running version and signed build identity, including
Stable promotions of identical candidate bytes. It keeps the applied package
and signed metadata in the adjacent `installed` folder and moves the last
one to `previous`. The previous installer is available after two successful
in-app updates. Recovery is manual. Verify the saved package against fresh
signed release metadata before using it for repair. An interrupted file
replacement may require reinstalling. Older installers predating the restart
handoff may require reopening Caelum.

### Linux

Omarchy uses the Arch package target when its system Python minor version matches
the package. Other derivative distribution IDs are not automatically accepted.

On Linux, choose **Update & restart** when an update is available to approve the download.
**Cancel** closes the confirmation. Accepted downloads go to `$XDG_DATA_HOME/caelum/updates/pending`
(normally `~/.local/share/caelum/updates/pending`), not the installation directory.
After download and verification, Caelum requests administrator authorization through
polkit, installs the package, and restarts the desktop app automatically. Pending
settings edits are saved before restarting. A queued download can be retried from Settings after reopening the app.

Installation stops an idle dictation service, takes its process lock, installs the
verified package with apt/dnf/pacman, then reloads the desktop and restarts dictation
if it had been running. Active recording, processing, unfinished work, or retryable
audio defers installation instead of losing speech. Finish or explicitly discard
that session and choose **Update & restart** to retry. Already queued hotkey requests are
blocked once the service has accepted the update shutdown.

Cancelled authorization or installation failure retains the pending download.
Use **Update & restart** to retry, or discard it in Settings → System. The dictation service may need manually starting after
a failed installation. Source checkouts, pip installations, AUR source packages,
unsupported architectures, Python versions, and mismatched OS releases must use
their original installation method; the updater does not replace those installs.

Configuration, credentials, and history are not part of the package payload and
are not deleted by an update. Native package installation is not a filesystem
transaction: an interrupted package manager can need repair through that package
manager. There is no automatic rollback or silent privilege escalation.

## Verification and trust

- The app compares the signed version to the installed package’s release identity during check, staging and installation. For a same-base RC upgrade, apt and dnf reinstall the verified local package and pacman upgrades from the local file.
- A detached Ed25519 signature authenticates the exact `update.json` bytes using
  the public key shipped in the installed package. A key downloaded beside an
  update is **never** trusted. RC manifests require the separate Nightly public key embedded in the installed package and a version matching the published RC tag. TLS verification stays enabled, environment proxy
  overrides are disabled, and redirects to HTTP are rejected before sending them.
- Signed metadata binds each supported target to a package filename, byte length,
  and SHA-256 digest. Metadata is limited to 64 KiB, raw signatures to 64 bytes, stable signature bundles to 4 KiB, and
  packages to 512 MiB. Compressed HTTP responses are rejected to keep these bounds.
- Metadata expires after at most 90 days. Bad signatures, unsupported targets,
  future/expired metadata, truncated downloads, wrong hashes, and downgrades outside the
  Nightly-to-Stable switch fail closed. A wrong system clock can prevent updates. If a release has expired, use
  a new signed release or install through the native package manager yourself.
- Downloads are staged in a private directory and only made pending after full
  verification. The privileged helper is the **already installed** root-owned
  script, launched with Python isolated mode. It repeats signature, freshness,
  compatibility, version, and digest checks. It copies a regular, non-symlink
  package to a private root-owned directory before checking its hash and invoking
  a fixed package-manager command with a clean environment. User-writable package
  paths are never handed to the privileged package manager.
- Initial installation and the release signing key are trust roots. Protect the
  repository, build workflow, protected release environment, and signing key.
  These controls do not defend against a compromised maintainer signing key,
  compromised root account, or malicious code already installed as the same user.

## Maintainer bootstrap (required before publishing)

No production private key is generated or committed by this implementation.
Until a public key has been provisioned, builds keep in-app updates disabled and
tag publishing fails closed rather than producing unsigned updater metadata.

1. On a trusted maintainer machine, generate an **Ed25519** key outside the repo:

   ```sh
   umask 077
   openssl genpkey -algorithm ED25519 -out /secure/location/caelum-update-private.pem
   openssl pkey -in /secure/location/caelum-update-private.pem -pubout \
     -out native/assets/update-public.pem
   ```

2. Review and commit **only** `native/assets/update-public.pem`. It is deliberately
   exempted from the repo's PEM ignore rule and included in native package payloads.
   Never place a private key anywhere under `native/assets`, which packaging copies.
3. The GitHub Actions **release** environment is the protected production signing
   environment. Keep required reviewers and restrict deployments to main only. Store the private PEM in its
   `CAELUM_UPDATE_SIGNING_KEY` environment secret using GitHub's secret UI. Do not
   paste it into chat, logs, build artifacts, or version control. Restrict who can
   alter release tags, workflow code, environment approvals, and secrets.
4. Generate a separate Ed25519 pair for Nightly using the same OpenSSL commands.
   Set the repository Actions **variable** `CAELUM_NIGHTLY_PUBLIC_KEY` to its public PEM
   before building packages. Set the protected **testing environment secret**
   `CAELUM_NIGHTLY_SIGNING_KEY` to its private PEM. The builder embeds only the
   public value in each native package. Testing publication checks the key pair
   and rejects a production signing key. For a Nightly key change, distribute the
   new public key in a Stable package before using the corresponding private key.
5. Bump all version manifests together to a new stable version. A main push builds
   a candidate artifact; `publish.yml` with channel `testing` publishes an RC.
   Test the exact candidate, then select `production` with manual acceptance completed.
   Tags are created by the publisher; do not push or move a release tag yourself.
6. CI builds Ubuntu 24.04/26.04, Debian 12, Arch, and Fedora 43 packages and smoke-installs
   them. Production requires that identical candidate to be published to testing.
   After release-environment approval, it verifies the testing assets, signs the
   native update manifest, checks that the private key matches the committed public
   key, uploads all files to a **draft**, then publishes it as latest stable.
   Development/testing jobs never receive the production signing key. PRs never publish.

`scripts/sign_release.py ASSET_DIRECTORY PRIVATE_KEY_PATH` reproduces manifest
signing locally. The CI secret is written to a temporary mode-600 file and removed
on exit. The native candidate workflow embeds the target and build ID for supported updates. Candidate provenance records the version, RC number, run and attempt.

Existing 0.2.0 installations without this updater must install the first
updater-enabled package manually. Keep the same signing key for later releases.
Changing only the public key in a future package will strand older installations;
follow the [stable key rotation procedure](releasing.md#signing-key-rotation).
If a release job fails after draft creation, retry the same candidate to resume matching uploads. Never overwrite an already published version
with different package bytes; release a higher version instead.

## Validation and release acceptance

`pytest tests/test_updates.py tests/test_orchestrator.py` covers real Ed25519
sign/verify round trips, tampering, expiry, rollback rejection, download limits,
HTTPS downgrade blocking, offline failures, staging, cancellation, privileged
reverification, root-owned snapshots, and idle/busy daemon shutdown. No test
performs a real privileged package installation.

For Windows, record the two build IDs, installer hashes, Windows version,
prompt count and resulting version on a fresh non-admin VM. Exercise the
ready notification, a locked session, recording, processing, focus wait,
retryable audio and a failed install followed by offline retry. Check synthetic
settings, history, credentials and shortcut bindings before and after. Exercise
manual recovery with the previous verified installer. Record any SmartScreen
prompt as an unmet acceptance criterion.

Before rollout, perform a two-version upgrade in clean VMs for every advertised
distribution: accept/later/download/discard, cancel polkit, resume on next launch,
defer during recording/retry, verify service restart, preserve config/history/keys,
and recover from an interrupted package manager. Real polkit agents and native
package-manager behavior require this acceptance testing; local mocked tests do
not certify them. Test the published GitHub release workflow after key provisioning.
