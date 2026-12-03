# Windows x64 setup and packaging

## Install the stable release

1. Open the [Caelum download page](https://parth-jadhav-2004.github.io/caelum/#download),
   choose Windows x64, and download the installer (`caelum-<version>-x64-setup.exe`).
   The page derives its **Signed SHA-256** value from Ed25519-authenticated release metadata.
2. In the download folder, run `Get-FileHash` in PowerShell. This example uses
   the 0.5.0 filename. Use the filename you downloaded.

   ```powershell
   Get-FileHash -Algorithm SHA256 .\caelum-0.5.0-x64-setup.exe
   ```

3. Compare the hash with **Signed SHA-256** on the download page. Letter case
   can differ. Run the installer only if the hashes match. The
   installer is unsigned, so Windows SmartScreen may show an unknown-publisher
   warning.

## Build on Windows

For optional local GPU inference see [NVIDIA setup and verification](nvidia.md).

The Windows and Linux apps share the React application, design tokens, navigation,
onboarding, settings, history and model catalog. The dictation pipeline,
JSON-lines contract, model validation and SQLite schema are shared.
Windows desktop integration lives in `python/caelum/windows_desktop.py`.

Install Node (see `.node-version`), Rust with the MSVC toolchain, Visual Studio
C++ Build Tools and Windows SDK, WebView2, Python 3.11+ and `uv`. From the
repository root in PowerShell:

```powershell
npm ci
python scripts/build_windows_runtime.py
src-tauri/windows-runtime/python.exe scripts/smoke_windows_engine.py
npx --no-install tauri build --bundles nsis
```

The current-user installer is in `src-tauri/target/release/bundle/nsis`.
Python, the microphone library and both local speech runtimes are bundled;
speech models are downloaded separately through setup as on Linux. For
interactive development after staging the runtime:

```powershell
uv sync --locked --python 3.12 --extra dev --extra whisper
npx --no-install tauri dev
```

## CI development artifact

The [Windows desktop Actions workflow](https://github.com/Parth-Jadhav-2004/caelum/actions/workflows/windows.yml)
builds an installer, installs it to a path with spaces, exercises the installed
Python engine and checks WebView2 frontend startup. Successful runs upload
`Caelum-Windows-x64` for development testing. Published Stable and Nightly installers have a signed update manifest and checksums.
Choose the channel in **Settings → System**.

For in-app updates, Caelum verifies the release manifest signature and the
installer's SHA-256 hash. The `.exe` itself is not Authenticode-signed, so
SmartScreen may prompt. **Installer opened** means setup has started. Caelum
closes so setup can replace its files and confirms the running version on next
launch. If setup was cancelled or blocked, use **Settings → System → Open
installer** to retry the staged download.

## Desktop behavior to verify on a Windows machine

- Complete setup with a real microphone, once with an online provider and once
  with a downloaded model and the network disconnected.
- Focus a browser text box and dictate a sentence with **Ctrl+Win** or your configured shortcut.
  The sentence should appear at the caret and the clipboard should keep its previous contents.
  Repeat at a Windows Terminal prompt and confirm the sentence appears without executing.
  In Notepad, select some text and check that dictation replaces the selection.
- Dictate a list into a browser editor or Windows Terminal. With **Paste formatted dictation** enabled, the original focused target receives Ctrl+V and the clipboard holds the complete list. Confirm the target preserves the line breaks. With both clipboard settings off, supported native controls still receive multiline text directly. If the target changes, inspect the result on Home using **View transcript**.
- Save the Dictionary rule “update the Redmi” → “update the README”. Dictate “update the Redmi” and “Redmi phone” in each target. Expect “update the README” and “Redmi phone”. If direct insertion is unavailable, **View transcript** should show the same corrected text. Browser and console integration tests use synthetic recognition and check the received characters in Edge, Chrome and a Windows console. Native Edit and RichEdit tests check selection replacement and clipboard preservation.
- Cancel with Escape, lock during capture, change input devices and test
  retry after a network interruption. Check tray hide/show and quit.
- Check light, dark and high-contrast appearances, the history calendar,
  export, dictionary, model switching, and Start Menu/startup shortcuts.

Config and setup metadata use `%APPDATA%\Caelum`; transcripts, models and the
update cache use `%LOCALAPPDATA%\Caelum`. Setup shows where each provider key
is saved. Caelum prefers Windows Credential Manager; if it cannot save there,
it encrypts the key for your Windows account using DPAPI before writing it to
`credentials.json`. Older plaintext entries are encrypted on first access. If
Windows cannot protect a key, Caelum reports the failure rather than saving a
plaintext copy. The GUI-owned service uses an in-process control channel;
Linux compositor, portal and Unix-socket CLI integrations are Linux-specific.
