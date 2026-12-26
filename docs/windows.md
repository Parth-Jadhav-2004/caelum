# Windows x64 setup and packaging

## Install the stable release

1. Open the [Caelum download page](https://caelum.parthjadhav.dev/),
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

Follow the [Windows toolchain and package steps](gpui-port.md). The installer and portable ZIP are under `dist/native/`. The installer registers Caelum Native separately. Close older instances before starting the new app because they share profile data.

## CI development artifact

The Windows desktop workflow tests the native build, installs it in portable mode and checks the catalog with a temporary profile. Manual and candidate runs produce **Caelum-Windows-x64** with shipping optimizations.

PRs produce **Caelum-Windows-x64-smoke** for installer and upgrade checks. They use release mode with compiler optimizations and link-time optimization off, and zlib compression. Manual and candidate installers use solid LZMA compression. Use a manual build for performance and size comparisons. Dependency changes on dev warm the PR cache without uploading an installer.

## Desktop behavior to verify on a Windows machine

- Complete setup with a real microphone, once with an online provider and once
  with a downloaded model and the network disconnected.
- Focus a browser text box and dictate a sentence with **Ctrl+Win** or your configured shortcut.
  The sentence should appear at the caret and the clipboard should remain unchanged.
  Repeat at a Windows Terminal prompt and confirm the sentence appears without executing.
  In Notepad, select some text and check that dictation replaces the selection.
- Dictate a list into a multiline editor. Confirm the line breaks and verify that clipboard contents and sequence number stay unchanged. In a supported Windows terminal, check that the text stays on one line without submitting. Switch fields during recording and return before release. Repeat with the original field unfocused until transcription finishes. Verify a single insertion on return and no changes to the other field. Stay away for 60 seconds and check **View transcript** on Home.
- Save the Dictionary rule “update the Redmi” → “update the README”. Dictate “update the Redmi” and “Redmi phone” in each target. Expect “update the README” and “Redmi phone”. If direct insertion is unavailable, **View transcript** should show the same corrected text. Browser and console integration tests use synthetic recognition and check the received characters in Edge, Chrome and a Windows console. Native Edit and RichEdit tests check selection replacement.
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
