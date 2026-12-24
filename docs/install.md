# Install Caelum

Download one package into an empty folder using the [direct download buttons](../README.md#install). Before running it, compare its SHA-256 with the [verified value for the exact filename and version](#verified-hashes-for-010). Stop if the package is missing or the hashes differ.

**Windows x64:** In PowerShell, run the command below. If the hash matches, open the installer. Windows SmartScreen may warn that the installer is unsigned. See [Windows setup](windows.md) for details.

```powershell
Get-FileHash -Algorithm SHA256 .\caelum-*-x64-setup.exe
```

**Linux x86-64:** Choose the package for your exact distribution and version. Hash the download first, then compare the result with the table below:

```sh
sha256sum ./YOUR_DOWNLOADED_PACKAGE
```

Run only the command for your download after its hash matches exactly:

- **Ubuntu 24.04, Ubuntu 26.04, or Debian 12** (`.deb`): `sudo apt install ./caelum_*.deb`
- **Fedora 43** (`.rpm`): `sudo dnf install ./caelum-*.rpm`
- **Arch Linux** (`.pkg.tar.zst`): `sudo pacman -U ./caelum-*.pkg.tar.zst`
- **AppImage** (Ubuntu 24.04-compatible userspace with WebKitGTK 4.1 and PortAudio): `chmod +x ./caelum-*.AppImage`, then `./caelum-*.AppImage`. The native Hyprland overlay also needs GTK 4, gtk4-layer-shell, and their introspection typelibs.

`SHA256SUMS` remains available as a convenience list, but a checksum downloaded beside a package is not independent authentication.


Open Caelum from the app launcher and follow the [first dictation guide](user-guide.md). For updates, use **Settings → System**. See [update channels](updates.md) for package support and verification.

## Verified hashes for 0.1.0

These hashes come from the [Stable 0.1.0 release](https://github.com/Parth-Jadhav-2004/caelum/releases/tag/v0.1.0). We verified the Ed25519 signature on the update manifest using trusted keys from the repository before copying the hashes here.

| Package | SHA-256 |
| --- | --- |
| `caelum-0.1.0-x86_64.AppImage` | `8d41aea8ceed99c3645cfa40faeaa24338041f1f2f3089fd57e66b009d512ccd` |
| `caelum-0.1.0-x64-setup.exe` | `f7cea2ff237b0d1c941163a1ea3707fa614c6a1649545e60e32b620f800d9582` |
| `caelum_0.1.0-1_ubuntu-24.04_amd64.deb` | `9aa1ed67458f913fa90bb8b0e97a8a154fe8f2b77c34e5ae010ec3460d9dccd0` |
| `caelum_0.1.0-1_ubuntu-26.04_amd64.deb` | `01cd654d1b4536db9b8c915749f4fe65f5e5c6a6c0aad138a96e5b57b6a86eee` |
| `caelum_0.1.0-1_debian-12_amd64.deb` | `5778badc67dfd8606de8cb2299119bdc358aceec6ad91a1600bf1f783b4c99ae` |
| `caelum-0.1.0-1-x86_64.pkg.tar.zst` | `ae46309fa56025b15bda6a1e019540021d01d2d58f49752f212b84c7a97033b8` |
| `caelum-0.1.0-1.fedora43.x86_64.rpm` | `462f36ab3652f2756a14702cc26659681396d0cd99303af442070424a4713a1f` |
