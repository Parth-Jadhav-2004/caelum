# Install Caelum

Open the [Caelum download page](https://parth-jadhav-2004.github.io/caelum/#download), choose your operating system, and download **one** package into an empty folder. The page publishes package names and SHA-256 hashes only after verifying Caelum's Ed25519-signed release metadata against the keys committed to the repository. Open a terminal in the download folder and compare your package with the page's **Signed SHA-256** value before running it.

**Windows x64:** In PowerShell, run the command below. Compare the hash with **Signed SHA-256** on the download page. If they match, open the installer. Windows SmartScreen may warn that the installer is unsigned. See [Windows setup](windows.md) for details.

```powershell
Get-FileHash -Algorithm SHA256 .\caelum-*-x64-setup.exe
```

**Linux x86-64:** Choose the package for your exact distribution and version. Hash the download first, then compare the result with **Signed SHA-256** on the download page:

```sh
sha256sum ./YOUR_DOWNLOADED_PACKAGE
```

Run only the command for your download after its hash matches exactly:

- **Ubuntu 24.04, Ubuntu 26.04, or Debian 12** (`.deb`): `sudo apt install ./caelum_*.deb`
- **Fedora 43** (`.rpm`): `sudo dnf install ./caelum-*.rpm`
- **Arch Linux** (`.pkg.tar.zst`): `sudo pacman -U ./caelum-*.pkg.tar.zst`
- **AppImage** (Ubuntu 24.04-compatible userspace with WebKitGTK 4.1 and PortAudio): `chmod +x ./caelum-*.AppImage`, then `./caelum-*.AppImage`. The native Hyprland overlay also needs GTK 4, gtk4-layer-shell, and their introspection typelibs.

`SHA256SUMS` remains available as a convenience list, but a checksum downloaded beside a package is not independent authentication. Use the signed value shown on the download page as the trusted comparison.


Open Caelum from the app launcher and follow the [first dictation guide](user-guide.md). For updates, use **Settings → System**. See [update channels](updates.md) for package support and verification.
