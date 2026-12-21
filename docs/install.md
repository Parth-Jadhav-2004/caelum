# Install Caelum

Open the [Caelum download page](https://caelum.parthjadhav.dev/), select **Download Caelum** and download **one** package into an empty folder. The [release inventory](../website/release.json) records SHA-256 hashes from authenticated release metadata. Find the exact release version and filename and use its `sha256` value. Stop if the version, filename or hash differs. Open a terminal in the download folder.

**Windows x64:** In PowerShell, run the command below. Compare the hash with the inventory value. If they match, open the installer. Windows SmartScreen may warn that the installer is unsigned. See [Windows setup](windows.md) for details.

```powershell
Get-FileHash -Algorithm SHA256 .\caelum-*-x64-setup.exe
```

**Linux x86-64:** Choose the package for your exact distribution and version. Hash the download first, then compare the result with the inventory value:

```sh
sha256sum ./YOUR_DOWNLOADED_PACKAGE
```

Run only the command for your download after its hash matches exactly:

- **Ubuntu 24.04, Ubuntu 26.04, or Debian 12** (`.deb`): `sudo apt install ./caelum_*.deb`
- **Fedora 43** (`.rpm`): `sudo dnf install ./caelum-*.rpm`
- **Arch Linux** (`.pkg.tar.zst`): `sudo pacman -U ./caelum-*.pkg.tar.zst`
- **AppImage** (Ubuntu 24.04-compatible userspace with WebKitGTK 4.1 and PortAudio): `chmod +x ./caelum-*.AppImage`, then `./caelum-*.AppImage`. The native Hyprland overlay also needs GTK 4, gtk4-layer-shell, and their introspection typelibs.

`SHA256SUMS` remains available as a convenience list, but a checksum downloaded beside a package is not independent authentication. Use the verified release inventory.


Open Caelum from the app launcher and follow the [first dictation guide](user-guide.md). For updates, use **Settings → System**. See [update channels](updates.md) for package support and verification.
