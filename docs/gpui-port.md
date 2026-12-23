# Porting Caelum to Rust and GPUI

The Rust desktop is developed on `dev`. Keep the shipping builds available for comparison and rollback until the replacement passes the desktop acceptance checks. The native executable must run without a browser, Tauri, Node, Python, or the sidecar. Speech inference still needs native numerical libraries and user-selected weights.

## Architecture and order of work

1. **Preserve profiles first.** Open the same TOML, credential records, setup progress, SQLite history, and model receipts. Test both directions with temporary files. Refuse malformed settings, preserve a complete backup before reset, and keep provider keys out of settings, errors and logs.
2. **Move dictation into Rust.** A single session owns the input target, bounded mono PCM, live levels, cancellation and retry expiry. Run microphone, HTTP and decoder work away from the render thread. Send typed results back to GPUI. Discard stale completions and never retry or upload implicitly.
3. **Port the speech paths.** Cover single and overlapping chunk requests, word stitching, online cleanup with validation, local formatting and exact dictionary rules. Keep practice separate. Reuse the pinned catalog, download only by request, verify files before loading and retain the working recognizer until its replacement succeeds.
4. **Connect desktop features.** Restore global hold and toggle, Escape, tray activation, login, lock and suspend, recording pill, media controls, foreground-field checks, direct insertion and recovery on Home. Exercise Win32, Hyprland, X11 and portal desktops separately.
5. **Port the screens.** Recreate resumable setup, Home, Insights, History, Dictionary, Settings, models and update controls as GPUI views. Use real microphone and session state. Carry over keyboard navigation, accessible names, focus, light and dark appearance and contrast.
6. **Qualify packaging.** Produce a stripped native build with one copy of each required decoder library, licenses and no weights. Verify update trust, clean installs, upgrades and rollback before changing signed distribution. Keep the website and shipping channel unchanged during the port.

## Interface

Use [the main shell](../src/App.tsx), [its stylesheet](../src/index.css), [theme tokens](../src/lib/themes.ts) and actual screens at `e46127c` as the visual reference. Compare the **client** area at the same DPI, date, language, profile and scroll offset. Retain the native version string and platform title bar. Avoid animating desktop views.

- At 1024 × 722 logical pixels, the 240 px sidebar has a 96 px brand header, then Home, History, Dictionary, Insights and Settings. Help and the version sit at the bottom. Below 768 px the opener toggles a sheet. Support Ctrl+B and Ctrl+K.
- Home starts at (272, 32). A single left-aligned card holds the shortcut, three daily counts and service state. Keep the recovery actions together and move them below the status on narrow cards. Latest dictations shows up to three 88 px rows. Keep the portable Linux recording action on portable Linux only.
- Group History by local date. Ctrl+F focuses search. Show the 280 px details column at 1024 px and up. Dictionary puts words above replacement rules. Apply the longest matching phrase first and break ties by the saved insertion order, including edits and previews. Insights uses the same daily aggregates and calendar.
- Settings auto-saves valid changes after 200 ms. Keep the seven groups in a 160 px column when the area beside the sidebar is at least 640 px wide. On smaller panes use compact navigation. Wrap labels, controls and export warnings before they collide. Keep the model picker inline here and in a grid during setup.
- Setup follows Welcome, optional Speech service, Microphone, Shortcut, Practice and Ready. Keep recording permission, editable practice text and verification distinct from normal dictation. Confirmations, sheets and the command menu contain keyboard focus and return it on dismissal.
- When settings cannot be read, retry after repair or write and verify a complete backup before restoring defaults. Clear old setup checks before publishing defaults so a completed local profile cannot authorize an online reset. Show the backup path until the user continues. Keep failed saves visible above the Settings groups. Display the unencrypted-key warning only for a configured key with a file record. A supported signed build surfaces verified updates with a persistent notice and a version marker. Recheck the selected version and refuse to exit with active or pending audio.
- Setup and Settings automatically select the last model requested for download or resume after it passes validation. When a download is paused, the pending model ID survives a restart in `models/pending-use.json` under the data directory. Resume downloads explicitly. If a file check fails, the model stays unavailable. With a matching receipt, restore the original files and select **Check files** again or request a fresh download. When a model is installed, validate it on the local worker before publishing the change. A failed file check makes the model eligible for repair. During a missing-model retry, the user can select another local model without changing where the retained audio can be sent.
- Both trays show a disabled status and shortcut, then Start dictation, Pause or Resume dictation, Open Caelum, Settings… and Quit Caelum. Pause leaves the service available. Stop discards pending audio, releases the shortcut and unloads the decoder. The service can be started again from System. For local dictation without fallback, the app starts verifying and loading the selected model after detecting at least 80 ms of speech and reaching the minimum recording time. The worker stays available during the recording. It gets the complete clip only after release. Practice, microphone tests and online fallback use their own consent and routing checks. When the idle timer frees a loaded model, the worker wakes the desktop to refresh Home, Settings and the tray. A pending retry or undelivered transcript stays available.
- Use a 120 × 36 px recording pill with 13 centered level bars, 24 px above the work area’s bottom edge. Show it only while starting and listening to dictation. Hide it on release or cancellation and reuse the dragged position on the next recording. On Windows, Hyprland and X11, drag the pill with the left mouse button without changing keyboard focus. On Linux the pill stays where you drop it until its window closes. Hiding it under Settings > Appearance and showing it again resets its position. Hyprland uses a transparent layer with pointer input confined to the rounded pill. X11 moves the popup within the work area. Other portable Wayland sessions keep using notifications. Use Escape and the configured shortcut for cancel and finish.

Check 480 × 480, the breakpoints just above and below 640, 768 and 1024, the 1100 × 780 default, and wider windows. Include light, dark, high contrast, Mint, Iris, Ochre, legacy preferences, empty states, failures and active sessions.

[GPUI](https://gpui.rs/) provides Rust views, focus, rendering and platform windows. Use the [published crates](https://gpui.rs/docs/) together, [background work](https://gpui.rs/docs/concepts/async/) for expensive tasks, and [accessible controls](https://gpui.rs/docs/app/accessibility/). [Windows](https://gpui.rs/docs/platforms/windows/) uses MSVC, the Windows SDK including fxc, Direct3D 11 and DirectWrite. Enable both [Linux backends](https://gpui.rs/docs/platforms/linux/) and test on real compositors.

## Build a test package

Work in `native/` on a 64-bit Windows or Linux host. Install Rust through rustup so the [pinned toolchain](../native/rust-toolchain.toml) is selected. Both platforms need a C++ compiler, CMake, Ninja and tar. The packaging program verifies the size and SHA-256 of every [prebuilt runtime archive](../native/assets/runtimes.json) and extracts only the required libraries and notices. Some publishers distribute native libraries inside wheel archives. Packaging reads the archive directly. The app never launches Python.

The packaged [Whisper extractor](../native/src/whisper.rs) uses the same single-threaded float32 mel projection as the reference. Both CPU and GPU decoding start with those features. On Linux x86-64-v4, the [power logarithm](../native/src/whisper/log10.rs) matches the rounding of the locked NumPy vector implementation. Other CPUs keep the scalar logarithm. When upgrading NumPy, compare both paths before interpreting any decoder differences. On first use it verifies the [private libraries](../native/src/blas.rs) beside the executable and loads [OpenBLAS](https://github.com/OpenMathLib/OpenBLAS) by absolute path. No system BLAS is required. Retain the publisher's original Linux library names and `$ORIGIN` paths. The smaller `portable-whisper` development configuration uses different math kernels and is unsuitable for the paired accuracy check. Use the packaged binary for that comparison.

- **Windows.** Open an x64 Developer PowerShell with MSVC, Windows SDK and the C++ tools on PATH. Release shaders use `fxc.exe`. Set `GPUI_FXC_PATH` to its full path if the SDK is not discovered. Install NSIS 3 and put `makensis.exe` on PATH or point `MAKENSIS` to it. Append `--no-installer` to make just the unpacked directory and ZIP. The [Cargo configuration](../native/.cargo/config.toml) selects the dynamic MSVC C runtime for the C++ bindings.
- **Linux.** Install the [GPUI development packages](https://gpui.rs/docs/platforms/linux/) for both Wayland and X11. Supply ALSA development headers, the PulseAudio client library, patchelf, a C++ standard library, pkg-config and GNU tar. The UI needs a graphical session and a functioning graphics driver. Wayland also needs `libwayland-egl.so.1`, which GPUI opens dynamically. For Wayland, the compositor must advertise a `wl_seat`. When testing with Weston, use a nested backend with input support. A headless compositor with no seat fails during GPUI initialization. Desktop integration depends on the compositor, session bus, tray host, accessibility and shortcut services available on the machine.

```sh
cargo run --locked --target-dir target/engine --no-default-features --features package --bin caelum-package -- --test
```

The outer Cargo command builds the [Rust packaging tool](../native/packaging/main.rs). Set `CAELUM_PACKAGE_CACHE` to an absolute archive directory to reuse a checked cache. The option after the second `--` determines how far it runs.

| Option | Work performed |
| --- | --- |
| `--prepare-only` | Fetch, verify and prepare the runtime libraries. |
| `--check` | Prepare the libraries, check formatting and Clippy, then run the native tests. The [pull request workflow](../.github/workflows/ci.yml) uses this on Windows and Linux. |
| `--test` | Run the tests and build the stripped release with `desktop,packaged-speech`. Collect notices, smoke-test `models list` outside the compiler environment, enforce the size limit and write packages with SHA-256 files to `dist/native/` at the repository root. |

On Linux the default output includes a portable tarball. To also build a distribution package on its target host, append one of `--distribution=debian-12`, `--distribution=ubuntu-24.04`, `--distribution=ubuntu-26.04`, `--distribution=arch`, `--distribution=fedora-43` or `--distribution=appimage`. Arch needs `zstd` and Fedora needs `rpmbuild`. For AppImage, the packager verifies the pinned builder and Type 2 runtime listed in the [runtime manifest](../native/assets/runtimes.json). Put both files in the package cache for offline assembly. For a package installed by the system package manager, `caelum`, `caelum-desktop` and `caelum-engine` link to one binary in `/opt/caelum/bin/`. Distribution selection does not sign a package or enable updates in a development build. Candidate workflows use these same distribution targets.

For a reproducible Linux tarball, set `SOURCE_DATE_EPOCH` to a fixed Unix timestamp and use the same staged files. The archive uses 0755 for directories and executables and 0644 for other files. On a minimal Debian or Ubuntu system using software rendering, install the recommended `libgl1-mesa-dri` and `mesa-vulkan-drivers` packages if APT recommendations are disabled.

## Try it without migrating a profile

Run the unpacked binary with an absolute, disposable `--profile`. Each example below uses its own directory. From the repository root on Windows, run the following in PowerShell.

```powershell
$testProfile = Join-Path ([IO.Path]::GetTempPath()) ("caelum-" + [guid]::NewGuid())
$app = (Resolve-Path "dist/native/Caelum-0.5.9-windows-x64/caelum.exe").Path
& $app --profile $testProfile models list | Out-Host
& $app --profile $testProfile app
```

On Linux extract the archive, then use the launcher in its `bin` directory.

```sh
profile="$(mktemp -d)"
./bin/caelum --profile "$profile" models list
./bin/caelum --profile "$profile" app
```

The isolated profile holds settings, setup and separate credentials under `config/`, with SQLite history, models and pending downloads under `data/`. Without this flag, the app opens the existing Caelum profile. Close both applications before switching between them on real data. Back up the profile before testing upgrades. Keep the old app available until rollback has been rehearsed.

Isolated profiles ignore system credentials and provider environment variables. Normal profiles honor stored credentials and deletion markers first. Without a stored record, the process environment can supply a provider key. On Linux the app also reads literal assignments from the private Caelum `environment` file, including `export NAME="value"`. It never executes the file or expands shell expressions.

The base download excludes speech weights and the optional NVIDIA runtime. To try offline dictation, use the model picker or `models download parakeet-v3` and `models verify parakeet-v3` on the **same** profile. For a synthetic run add `--input-wav /absolute/path/to/clip.wav` to the launch command with a mono 16 kHz PCM16 file. This replaces the microphone and disables automatic text insertion. Select local speech and disable online fallback for offline testing. The `hud-demo --seconds 2` command shows synthetic levels for two seconds without a capture. The recording pill has **only the 13 level bars**, no symbols or labels, including in high contrast.

### Desktop and automation commands

The [native command handler](../native/src/cli.rs) accepts `app`, `--background` and `serve`. Use `--profile` for the launch and every command that acts on that instance. A `--config` path selects a settings file and leaves history and model storage in the chosen profile. Each custom settings path gets a private credential and onboarding namespace under the profile configuration directory. It cannot read the profile keyring, environment credentials or completed setup, and credentials saved through it are accepted only for the normalized provider origins that were validated.

| Task | Commands after `caelum --profile DIR` |
| --- | --- |
| Open the running app or its settings | `control open`, `control settings` |
| Inspect or change service state | `control status`, `control pause`, `control resume`, `control reload`, `control shutdown` |
| Drive a recording | `control toggle`, `control start TOKEN`, `control stop TOKEN`, `control cancel TOKEN`, `control retry` |
| Inspect a machine or create a new configuration | `doctor`, `devices`, `init` |
| Manage local components | `models list`, `models download ID`, `models verify ID`, `models remove ID`, `install-nvidia` |
| Ask an online provider for available models | `models stt`, `models cleanup` |

Use one new token per push-to-talk gesture and pass the same token when stopping or cancelling. On Hyprland, `control start TOKEN ADDRESS` can identify the original window. For a replay, start the application with `--input-wav` first. A normal recording command can capture the microphone and send audio to the configured provider. `doctor` inspects the configured input, so omit it in a hardware-free test.

## Check recognition independently of delivery

The [fixture downloader](../scripts/download-local-fixtures.py) can prepare three public samples before going offline. To reproduce the 73-speaker check, place the original `test-clean.tar.gz` and `test-other.tar.gz` from [LibriSpeech](https://www.openslr.org/12/) in a local directory. Run the following commands in the reference checkout’s locked `whisper` environment from the root of this branch.

```sh
python scripts/prepare-accuracy-corpus.py /path/to/archives /path/to/new-corpus
```

The [preparation script](../scripts/prepare-accuracy-corpus.py) checks both archives and the [fixed WAV digests](../native/tests/fixtures/librispeech.json), then emits `quick.json` for the first 16 clips and `manifest.json` for all 73. It never downloads speech or weights.

For paired replay only, prepare a separate reference checkout at commit 821e74f with its locked local and whisper extras. Use [the offline comparison script](../scripts/compare-native-accuracy.py) with an isolated profile containing the selected models. It takes the same installed and verified weights, WAVs, preferences and CPU thread count on each side. Use the [benchmark manifest format](../native/src/cli/benchmark.rs) with a list of objects holding `id`, `audio` and an optional `reference` text path, relative to the manifest. The script runs the reference and native programs sequentially. It passes generated transcripts through a pipe, compares raw and formatted results separately, and writes numeric results without recording the transcript. It needs no API key or microphone. Use only public or synthetic recordings and non-sensitive fixture names.

```sh
/path/to/reference/.venv/bin/python scripts/compare-native-accuracy.py /path/to/fixtures/manifest.json \
  --reference-source /path/to/reference --native /path/to/caelum \
  --profile /path/to/isolated-profile --model parakeet-v3 \
  --threads 4 --output /path/to/new-report.json
```

Use a fresh report name for each model. With all weights installed, pass `--model all --output /path/to/new-directory` to run each reference and replacement in sequence. The directory receives one report per model and a `summary.json` with word counts, total edits, and IDs of changed, repeated and worse clips. Exit status is nonzero on a mismatch, even for punctuation. Review each changed utterance, including leading and trailing words, repetition, numbers, proper names, vocabulary and formatting. An unchanged average word error rate can mask a worse result on an individual clip. Use `benchmark` separately for latency and memory. Online benchmarks require explicit upload consent.

### Check a Linux package offline

Run [the Linux smoke test](../scripts/smoke-native-linux.sh) from the repository root in a disposable session. Pass the installed executable, the portable `bin/caelum` or an executable AppImage. Supply a copied, verified Parakeet 110M directory with its receipt, a short mono 16 kHz PCM16 WAV that this model recognizes correctly, the reference text and a new output directory. For a native package or extracted tarball, also pass the installed desktop entry. The command needs Bash, coreutils, jq, Xvfb, xauth, xdotool, xwininfo and xwd. Checking a launcher also needs desktop-file-validate.

```sh
bash scripts/smoke-native-linux.sh /usr/bin/caelum \
  /tmp/test-models/parakeet-v3 /tmp/samples/one.wav /tmp/samples/one.txt \
  /tmp/caelum-smoke /usr/share/applications/io.caelum.Dictation.desktop
```

The script creates and removes its own temporary profile, leaving the supplied model directory untouched. It opens setup on a private X server, checks the control socket and shutdown, verifies the copied weights, and replays the recording through the local CPU benchmark. It requires zero word errors and zero HTTP calls. Inspect `setup.xwd` for a readable first frame. Repeat with `CAELUM_TEST_NO_SYSTEM_FONTS=1` and a fresh results directory to check the embedded fallback with an empty fontconfig directory. This mode needs `fc-list`. Also check a clean dependency-only Arch installation so fonts pulled in by the QA tools cannot mask missing dependencies. Check the ordinary AppImage mount and the `APPIMAGE_EXTRACT_AND_RUN=1` path separately. Interactive tests of shortcuts, the tray, recording and focused-field delivery require a separate disposable session and the [desktop checklist](acceptance.md).

## Measurement and cutover

See [verification results](gpui-validation.md) for the per-model CPU comparison, including individual recordings where word errors increased, profile exchange and platform coverage.

The existing Windows installation measured 481,157,647 bytes under `engine` plus a 10,570,752 byte executable. The 0.5.8 setup download on this host was 102,186,129 bytes. Those measurements cover different things. Compare installed code and bundled dependencies against **400,000,000 bytes**, report the compressed artifact separately, and exclude only user data and separately downloaded weights. Record launch-to-first-frame time and idle memory on the same hardware. Compare capture-to-delivery using the same audio and model with a warm and cold decoder.

Test with disposable profiles, synthetic audio and loopback providers. Use the [acceptance checklist](acceptance.md) for actual microphone, provider, accessibility, direct insertion, multi-monitor, lock, tray, and update rehearsals. Report untested combinations explicitly. Passing unit tests alone cannot qualify a signed release.
