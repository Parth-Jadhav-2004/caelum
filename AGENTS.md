# Working on Caelum

Branch from `dev` and target changes there. Update this guide when a change moves an entry point, changes a screen’s behavior or affects where user data goes. [Contribution and release workflow](CONTRIBUTING.md)

| Area | Entry points and responsibilities |
| --- | --- |
| Setup | [Setup screen](src/features/setup.tsx) and [onboarding](python/caelum/onboarding.py) select speech mode, check the mic and shortcut, and run consented practice. |
| Home and delivery | [Dashboard](src/features/dashboard.tsx) and [orchestrator](python/caelum/orchestrator.py) share recording state with the tray. Home displays each key of the native shortcut as a keycap and shows daily activity below it. Capture stays in memory. [Providers](python/caelum/providers.py) select local or online recognition and cleanup before delivery. For formatted text, [Linux](python/caelum/linux.py), [portable X11](python/caelum/portable.py) and [Windows](python/caelum/windows_desktop.py) can paste into the original target using the system clipboard. X11 reads the application class with `xprop` to identify terminal and Caelum windows. Windows checks focus changes before every simulated keystroke and verifies clipboard ownership and sequence before paste. Home can reveal undelivered text on request. |
| History and Insights | [History UI](src/features/history.tsx) and [SQLite storage](python/caelum/history.py) manage saved final text, retention, exports and usage totals. |
| Dictionary | [Settings editor](src/features/settings.tsx) manages vocabulary hints and exact replacements. [Dictionary matcher](python/caelum/dictionary.py) applies eligible rules once after cleanup. The engine actually used determines scope after fallback. |
| Settings and updates | [Configuration and migrations](python/caelum/config.py) preserve saved preferences. [Credentials](python/caelum/credentials.py) use separate storage. [Updater](python/caelum/updates.py) verifies signed channel metadata and native package hashes. |
| Product website | [Download UI](website/app.js) selects a package and displays its signed SHA-256 before installation. [Release generation](scripts/update-website-release.py) verifies Ed25519 metadata against the committed updater trust policy and withholds unauthenticated downloads. |
| Desktop bridge | [Frontend IPC](src/lib/ipc.ts) calls [Rust transport](src-tauri/src/transport.rs), then the [Python sidecar](python/caelum/sidecar.py). Regenerate both checked-in contracts after changing settings fields or IPC descriptors. [IPC reference](docs/ipc.md) |

Run `npm run check`, `uv run pytest -q` and `uv run ruff check python tests scripts`. For contracts, run `uv run python scripts/generate-contracts.py`. Use isolated profiles for tests. [Native build commands](docs/desktop-reference.md) · [Desktop acceptance](docs/acceptance.md) · [Release procedure](docs/releasing.md) · [Website and aggregate download counts](website/README.md)
