# Code signing policy

**Proposal for [#258](https://github.com/Parth-Jadhav-2004/caelum/issues/258).** Windows builds currently lack Authenticode signatures. This draft records no application, approval or active signing service. Follow [Windows setup](windows.md) to check the installer against the authenticated download hash.

## Proposed policy for Windows releases

Only Caelum’s own `caelum.exe` and Windows x64 NSIS setup executable from a public [Desktop candidate](../.github/workflows/release.yml) run qualify. Exclude pull requests, standalone builds, local uploads and third-party DLLs from signing. Keep upstream signatures intact.

The proposed initial author, reviewer and approver is [@Parth-Jadhav-2004](https://github.com/Parth-Jadhav-2004), the repository owner. Confirm consent and publish the complete roster or public team links before adoption. All team members must use MFA on GitHub and SignPath.

| Role | Proposed assignment and responsibility |
| --- | --- |
| Authors | Repository maintainers trusted to commit changes without further review. |
| Reviewers | Maintainers who review every outside contribution before merge, including build scripts, dependencies and workflows. |
| Approvers | Release owners trusted by the team who manually approve each signing request after matching the repository, ref, commit, run, attempt and artifact to the reviewed candidate. Reject any mismatch. |

The [privacy policy](privacy.md) describes local history, model downloads, online transcription and cleanup. Provider policies also apply when audio or text leaves the device. Report suspected misuse through [private security reporting](../SECURITY.md). Maintainers will help the Foundation investigate and identify the affected builds.

## Before applying

Use the [Foundation conditions](https://signpath.org/terms) to prepare evidence for the [application](https://signpath.org/apply).

- [ ] Confirm repository ownership, role assignments and GitHub MFA. Confirm SignPath MFA as accounts are provisioned. Keep account recovery details private.
- [ ] Collect links to the [public source](https://github.com/Parth-Jadhav-2004/caelum), [MIT license](../LICENSE), [download page](https://caelum.parthjadhav.dev/), recent maintenance, [published Windows installers](https://github.com/Parth-Jadhav-2004/caelum/releases) and corresponding hosted build logs. Verify that the native package being proposed has shipped in that form. Distinguish legacy releases from native builds. Include verifiable usage or download counts for reputation review.
- [ ] Check the packaged notices, [runtime inventory](../native/assets/runtimes.json) and dependencies for OSI-approved licenses, proprietary components and commercial dual licensing. Document any system library exceptions.
- [ ] Review [installation and removal](../native/packaging/windows.nsi) for system-change warnings and uninstall support. Check provider privacy links, update checks and other network transfers. If user data goes to a destination the user did not specify, disclose it in the privacy policy, show the policy during installation and offer an installer opt-out before proceeding.
- [ ] Link **Code signing policy** from the homepage, download and release pages. Keep the proposal status visible pending approval. Once service is active, include the required credit “Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/)”.

## After approval, before Stable promotion

1. Configure [GitHub origin verification](https://docs.signpath.io/trusted-build-systems/github) for this repository and the hosted [Windows job](../.github/workflows/windows.yml). Restrict requests to reviewed candidate runs on `dev` or `main`. Confirm the reusable workflow and both artifact handoffs with SignPath. Require manual approval and restrict credentials to that release path.
2. Enforce product name `Caelum` and the same product version on both files. Compare the [app resource](../native/assets/caelum.rc) with [Cargo](../native/Cargo.toml) and inspect the compiled setup resource. NSIS sets `VIProductVersion` but lacks an explicit `ProductVersion` string. Resolve any missing or inconsistent metadata before signing.
3. Split the [packager](../native/packaging/main.rs) at staging. Sign, timestamp and verify the app before creating the ZIP and NSIS installer. Sign, timestamp and verify setup before computing its checksum, testing installation and upgrades, and uploading `Caelum-Windows-x64`. Stop on rejection, timeout or verification failure. Never substitute an unsigned artifact.
4. Generate provenance and signed update metadata from the final installer. On a disposable clean Windows VM, download setup through a browser. Record the Windows version, browser, SHA-256, publisher and SmartScreen result. Verify setup before running it and verify the installed app against the signed staging hash. With Windows SDK [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool), set `$installer` and `$installedApp` to the two full paths and run the corresponding check at each stage.

   ```powershell
   signtool verify /pa /v /tw $installer
   if ($LASTEXITCODE -ne 0) { throw 'Setup signature or timestamp check failed' }
   signtool verify /pa /v /tw $installedApp
   if ($LASTEXITCODE -ne 0) { throw 'App signature or timestamp check failed' }
   ```

   Require **SignPath Foundation** as publisher and a valid timestamp on both. Attach verification output to the [acceptance record](acceptance.md). Keep [SmartScreen guidance](https://github.com/Parth-Jadhav-2004/caelum/issues/254) until clean downloads demonstrate the warning has cleared.
5. [Promote the same bytes](releasing.md) from Nightly to Stable. Any rebuild or re-signing requires a new RC.
