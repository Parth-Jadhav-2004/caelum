# Install Caelum

Select **Download Caelum** on the [website](https://caelum.parthjadhav.dev/) or use the [direct download buttons](../README.md#install). Save one package in an empty folder. Before running it, compare its SHA-256 with the [verified value for the exact filename and version](#verified-hashes-for-059). Stop if the package is missing or the hashes differ.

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

## Verified hashes for 0.5.9

The [verified release inventory](../website/release.json) lists the same filenames and hashes for the [Stable 0.5.9 release](https://github.com/Parth-Jadhav-2004/caelum/releases/tag/v0.5.9). We verified the Ed25519 signature on the update manifest using trusted keys from the repository before copying the hashes here.

| Package | SHA-256 |
| --- | --- |
| `caelum-0.5.9-x86_64.AppImage` | `5bbff432f5f85056f939db030a334a3a1239307b567b3b4a2dba764bfb6f07d3` |
| `caelum-0.5.9-x64-setup.exe` | `8f2253fd18fed587245392d1999e1a250bdb15698f32b4bad7f47a51c1c529c9` |
| `caelum_0.5.9-1_ubuntu-24.04_amd64.deb` | `60f153304492e3c9fb427bdb6c65049a8e98d00ef0973bb1c91a9cccf2dce740` |
| `caelum_0.5.9-1_ubuntu-26.04_amd64.deb` | `4258267bef0a358ef258c9519f301cabaa77cc504f9579ef039f9b5f510fa50a` |
| `caelum_0.5.9-1_debian-12_amd64.deb` | `e7af198fc6f4cd5eaa04b23e995714d9d25cce5cb86afd367457058d3e966505` |
| `caelum-0.5.9-1-x86_64.pkg.tar.zst` | `5a6e3493d8832d6a25898242d489b4775ad2c140290dade2fbccb3e20a10cd0b` |
| `caelum-0.5.9-1.fedora43.x86_64.rpm` | `fe4e3cd943017885a7c9a4fa56b1ea53abf725d2cdd56f140b1c9aa504f4111d` |
