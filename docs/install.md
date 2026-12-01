# Install Caelum

From the [latest stable release](https://github.com/Parth-Jadhav-2004/caelum/releases/latest), download **one** package for your operating system and `SHA256SUMS` into an empty folder. Open a terminal in that folder.

**Windows x64:** In PowerShell, run the command below. Compare the hash with the entry for your `.exe` in `SHA256SUMS`. If they match, open the installer. Windows SmartScreen may warn that the installer is unsigned. See [Windows setup](windows.md) for details.

```powershell
Get-FileHash -Algorithm SHA256 .\caelum-*-x64-setup.exe
```

**Linux x86-64:** Choose the package for your exact distribution and version. Verify the download first:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

Once your package reports `OK`, run only the command for your download:

- **Ubuntu 24.04, Ubuntu 26.04, or Debian 12** (`.deb`): `sudo apt install ./caelum_*.deb`
- **Fedora 43** (`.rpm`): `sudo dnf install ./caelum-*.rpm`
- **Arch Linux** (`.pkg.tar.zst`): `sudo pacman -U ./caelum-*.pkg.tar.zst`
- **AppImage** (Ubuntu 24.04-compatible userspace with WebKitGTK 4.1 and PortAudio): `chmod +x ./caelum-*.AppImage`, then `./caelum-*.AppImage`. The native Hyprland overlay also needs GTK 4, gtk4-layer-shell, and their introspection typelibs.


Open Caelum from the app launcher and follow the [first dictation guide](user-guide.md). For updates, use **Settings → System**. See [update channels](updates.md) for package support and verification.
