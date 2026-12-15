# Contributing to Caelum

Branch from `dev` and target changes at `dev`, including website, documentation and release preparation. The only PR to `main` is a release promotion from `dev`: use a merge commit and preserve the exact tested tree. See [the release procedure](docs/releasing.md).

Stable is GitHub Latest (`vX.Y.Z`). Testing releases use `vX.Y.Z-rc.N`. Ordinary builds stay in Actions. Include user-visible changes in the next version’s CHANGELOG section.

Use the pinned Node/Rust toolchains, locked npm/Python/Cargo dependencies, and the
commands in the [desktop development reference](docs/desktop-reference.md#development) and [release procedure](docs/releasing.md).
Run relevant tests before opening a change. For IPC changes, regenerate both
contracts and add a failure-path test; see [docs/ipc.md](docs/ipc.md).

For the shipping desktop, keep capture, provider and history logic in Python and UI components in React/shadcn. The separate [GPUI port](docs/gpui-port.md) keeps these paths in Rust. Use isolated test profiles and compare the same recordings and models on both paths before changing speech behavior.
Use semantic theme tokens, real recording state, accessible labels, keyboard
controls, and reduced motion. Use one short CHANGELOG bullet per user-visible outcome. Group related fixes and put test evidence in the PR or release qualification issue.
Do not add fabricated waveform activity, transcript telemetry, or credentials
in logs, screenshots, fixtures, issue reports, or build artifacts.

Use temporary XDG directories for tests. Hardware/provider/compositor tests require
explicit local setup; skipped tests do not establish platform compatibility.
Document the distro, desktop session, device class and provider tested without
including audio, API keys or private transcripts.

Report reproducible bugs with the issue template. For security concerns follow
[SECURITY.md](SECURITY.md). Caelum is MIT-licensed; preserve the project license and third-party notices.
