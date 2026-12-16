# Contributing to Caelum

Branch from `dev` and target changes at `dev`, including website, documentation and release preparation. The only PR to `main` is a release promotion from `dev`: use a merge commit and preserve the exact tested tree. See [the release procedure](docs/releasing.md).

Stable is GitHub Latest (`vX.Y.Z`). Testing releases use `vX.Y.Z-rc.N`. Ordinary builds stay in Actions. Include user-visible changes in the next version’s CHANGELOG section.

Use the pinned Rust toolchain in `native/` for the [GPUI desktop](docs/gpui-port.md). Keep UI, capture, providers and history in Rust. Use an archived checkout at 821e74f for paired replay when changing speech behavior. Follow the [development instructions](docs/desktop-reference.md#development) and [release procedure](docs/releasing.md).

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
