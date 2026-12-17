# Try the native development app on this Linux PC

Build on Linux with the [GPUI prerequisites](gpui-port.md). From the repository root, use an isolated profile.

```bash
(cd native && cargo run --locked --target-dir target/engine --no-default-features --features package --bin caelum-package -- --test)
profile=$(mktemp -d)
dist/native/Caelum-*-linux-x64/bin/caelum --profile "$profile" app
```

Use a disposable VM with a private editor for system integrations disabled by isolated profiles.

1. **Local:** on a fresh profile choose **On this computer**. Download a compatible model (Parakeet 110M is a small English option). Disconnect the network after it is ready. Run practice, then Record → speak → Finish recording. No online fallback, key or upload consent should be needed.
2. **Online:** launch another fresh profile. Choose **Online**, enter your own key and review the consent. Repeat with cleanup off/on. Speak “Start Caelum test number forty two and finish here.” Check both boundary words, name and number; try silence. Do not post the transcript or key.
3. **Portable:** deny a global shortcut and use the on-screen controls. Check **View transcript** on Home. Use the shortcut in a supported editor and check direct insertion with history on and off. Confirm the clipboard stays unchanged. Cancel once and quit/reopen. Note desktop/session, mic, SHA and result. A Hyprland portable run is useful but does not certify GNOME, KDE or X11. For a release decision use the actual RC package and [complete acceptance procedure](acceptance.md).
