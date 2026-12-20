# GPUI desktop acceptance

Passing automated tests and compiling the app do not certify physical desktop
behavior. Check the items below on the release host before publishing.

## Native replacement

Use [the GPUI build and fixture instructions](gpui-port.md) for the replacement executable. The following checks also apply when replacing the desktop shell and speech engine.

- Test with two disposable profiles. Verify settings, setup progress, credentials, model receipts and history through an upgrade and a rollback. Check that launching either profile does not affect the other. Enter two spelling rules for different capitalizations of the same phrase. Check that the first wins before and after updating it, removing a neighboring rule and reopening the profile in each app.
- Compare the screens, tasks, focus sequences, dialogs and themes. Small changes in spacing and font rendering are acceptable. At 480 px and with the 768 px sidebar, confirm the entire retry instruction, both actions, the recovery text and the export warning remain readable. Resize with Settings open and use the shortcuts and drop-downs without controls covering labels. Tab and Shift+Tab through long lists and Settings groups. Check the focused control and the menu it opens are visible, including after Escape returns focus to a row. Scroll away deliberately and check that the view stays where you left it until the next keyboard move. On Windows, Hyprland and X11, drag the recording pill across the work area, including rapid moves and releases outside the original bounds. Confirm the editor keeps keyboard focus, clicks outside the pill reach the underlying app, all 13 bars respond during capture and the pill disappears afterward and returns at its dragged position on the next shortcut. Hide and restore the pill in Settings > Appearance and verify the switch survives a restart.
- Corrupt only disposable copies of settings and history. Compare backup bytes, retry with a repaired file and verify the path at minimum width. Check storage errors on Home, History and Insights. Retry after repair, including an out-of-order response. Lock and unlock the settings file during auto-save. Verify the error details clear after saving succeeds.
- In setup, open the saved-key confirmation on top of the provider sheet. Tab from Cancel to Remove key and use Escape. Check focus returns to the original button, then to the sheet opener. Check a private model copy before and after changing a byte. Restore the file, recheck, and verify the warning clears. Cancel a removal and check the name and size.
- Pause a setup download, restart and confirm the chosen model is remembered without new network activity. Cancel and verify the pending choice clears. Check a corrupted copy of a model, restore it and verify again. On a missing-model error, choose a working local model and retry the same recording. Changing provider must never silently send retained local audio online.
- On each desktop, check the status, shortcut, tray icon and five commands while idle, busy, paused, stopped and awaiting retry. Confirm Start uses the original input or retains the result. Test a microphone sample while stopped and verify the service stays stopped. Check a short tap, silence, cancellation during loading and an utterance longer than the idle timeout. Start with a cold model, repeat while warm, then wait for eviction and repeat. Compare the full transcripts and release times. Verify a changed timeout, a different model or device, a retry and retention of undelivered text after eviction. Try the signed update flow only in a disposable installation. Reject a changed package and refuse to quit for an update if audio remains pending.
- Run the offline paired comparison for each model. Review every changed utterance in raw and formatted output, especially first and last words, repeated phrases, negations, numbers, names, list boundaries and dictionary scope. Check labels and per-clip regressions separately from the aggregate. Repeat disputed clips under identical settings, keeping earlier results.
- Exercise the installed app with a real microphone and consenting test providers before release. Check direct 16 kHz mono PCM, stereo and native-rate fallback, headset changes, interrupted capture, long pauses, the time limit, partial online failures and retry. Verify no audio reaches a provider during local-only tests.
- Measure time to a visible frame, idle resource use, release-to-result latency and installed bytes on a clean host. Verify each supported installer, signature, update, login shortcut, uninstall and return to the previous build. Keep installed code and required libraries below 400,000,000 bytes before adding optional models or accelerators.

## Automated checks

```sh
node --test website/release-check.mjs
uv sync --locked --extra dev
uv run ruff check tests scripts
uv run pytest -q
bash scripts/check-workflows.sh
cd native
cargo run --locked --target-dir target/engine --no-default-features --features package --bin caelum-package -- --check
```

## Release-host checks (not established by mocks)

- [ ] First run and resumed key management, separate provider keys, keyring unlock
  and owner-only unencrypted fallback disclosure; provider failures never reveal keys.
- [ ] Real local microphone test and consented practice; no audio written to disk.
- [ ] USB/Bluetooth/default-device capture, missing sources, unplug/reconnect.
- [ ] Actual Groq transcription and optional cleanup, history saving on/off,
  raw fallback, empty speech, quota/offline retry, expiry and discard.
- [ ] Physical hold/toggle hotkey, both modifier orders, Escape and conflicts;
  portable portal approval/rejection and manual Record/Finish fallback.
- [ ] Main window Home/Statistics/History/Settings, search/export/delete,
  autosave errors, sidebar, dark/light/system, keyboard-only and screen reader.
- [ ] Native overlay appears on the intended output, stays click-through,
  preserves focus, and dismisses correctly; scale 100–200%, mixed monitors.
- [ ] Portable notification feedback and direct insertion and undelivered text on Home on GNOME/KDE/X11.
- [ ] MPRIS pauses only playing media and resumes safely after completion/cancel.
- [ ] Lock/suspend cancels capture; no late insertion after unlock.
- [ ] Closing hides only with a working tray; watcher loss reopens the window;
  tray open/pause/resume/quit, single-action quit during active work, second-instance activation.
- [ ] Parent/sidecar/HUD failure stops recording; no orphan capture/hotkey bindings.
- [ ] App-launcher discovery and next-login autostart with provider credentials.
- [ ] Install each target-native .deb/.rpm/Arch package in a clean desktop image,
  launch without pip, upgrade existing 0.3.9 data, signed update/restart and rejection
  of corrupted/expired/wrong-target packages.

Run live desktop checks in a disposable VM with a dedicated session, synthetic audio and a private test editor. The Rust suite uses temporary profiles. Release tooling tests use isolated config and data directories.

## Package smoke tests

Run [the offline Linux smoke test](gpui-port.md) against each installed package with isolated profiles, including a minimal system without fonts. Test Windows installation and removal in a disposable session.

## Candidate promotion

Follow [releasing.md](releasing.md). Linux candidate checks install each package and run the catalog and synthetic meter under an isolated profile. Windows checks exercise the portable installer and catalog.
The automated gate does not replace the physical/session checklist above. Record
the candidate run/SHA and manual results before attesting qualification in the
promotion workflow. Published tags/assets cannot be replaced by that workflow.

- [ ] In a disposable desktop session, seed the clipboard with a synthetic marker. Monitor ownership and change events through dictation, focus loss, retry and failed delivery. Verify no writes, even temporary ones. Check automatic list formatting in a multiline editor.
- [ ] In a disposable Windows VM, dictate a synthetic 30-word sentence into an empty Chromium text area and a private T3 Code composer. Check for a single visible update, then type at the caret and confirm the draft survives a redraw. Repeat with existing text and a selection. Verify surrounding text survives, focus changes prevent misdelivery and a delayed acknowledgement never duplicates the sentence.

### Portable first insertion — record once per real session

Use a disposable account on Ubuntu GNOME Wayland, KDE Plasma Wayland, and one X11 desktop. Start from the public RC release, compare the package hash with the reviewed signed manifest, check the package version, and write down candidate run/attempt/SHA, package hash, distro, desktop/session version, audio device, tester/date and outcome. Deny the portal shortcut first, then grant it if supported. Focus a disposable editor and use the shortcut. Verify the transcript appears at the caret. Repeat with history disabled and verify the list still arrives and no history row is added. With the editor closed during recording, confirm Home offers View transcript. Repeat for both engines. Local: provision the model, disconnect networking, and complete practice without keys. Online: tester explicitly consents and uses their own key; test cleanup off/on. Never attach credentials, audio or private transcripts.

Before recording, agree on the synthetic phrase **“Start Caelum test number forty two and finish here.”** Require both boundary words, the name and number (digits or words), no missing content, and no invented words on silence. Report counts/pass/fail rather than retaining private speech. Repeat on a built-in and USB/Bluetooth mic, unplug/reconnect, switch away from a wrong input and retry. Complete the lifecycle list above, keyboard-only, screen reader and 200% scaling. Hyprland needs its own hold/release, HUD and original-window insertion test before showing it in launch media.

For upgrades, seed disposable stable 0.4.2 settings and history, snapshot the VM, exercise signature/hash rejection and a correctly signed staged update through polkit, restart and verify preserved settings/history. Rehearse restoring the snapshot. Use a controlled staging trust setup for rehearsal, never the production signing secret on a test machine, and record which trust path was tested. A manual RC package install is not a signed updater test. Leave main gated if an authorized signed rehearsal is unavailable.


For channel-aware packages, seed an existing Stable profile with launch checks off.
Check manually, opt into Nightly, install two numbered RCs of the same base
version and verify the running build after each restart. Cancel and retry
authorization or Windows Setup. Return to Stable with an RC staged and verify
the RC can no longer be installed. Exercise promotion from both the accepted RC
and a different RC, and confirm settings, history and the launch-check preference.

## Upgrade from signed v0.5.8 and roll back

Use disposable Windows and Linux desktops with empty homes and synthetic data. Record the OS, session, RC tag, source SHA, run, attempt, package name, SHA-256 and trust path for each result. Mark each check passed, unsupported, failed or untested. The v0.5.8 fixture tests settings and SQLite compatibility only.

1. Verify the published stable package against signed metadata. Install it, set a custom shortcut and theme, save synthetic history, provision a model and record its receipt. Record only whether a disposable key is available. Snapshot the machine.
2. Test the exact published Testing RC with the updater. Scope any rehearsal trust to the disposable machine. Verify a modified copy is rejected before installation. On Windows confirm the existing Caelum registration upgrades in place. On Linux record the supported package manager and package.
3. Restart, verify the shortcut, settings, history, receipt, offline dictation and key availability. Check uninstall and retained data separately on a clone.
4. Restore the snapshot, launch stable and repeat the data checks. Record failures and limitations with the RC evidence. Never downgrade a live profile in place.
