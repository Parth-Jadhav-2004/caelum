# Install on Linux

Choose a package for your x86-64 distribution or use the portable AppImage. {{appImage}} On-device transcription requires AVX2 and enough available memory for the selected model.

## Choose a package

Select **Download Caelum** on the [Caelum homepage](/). If a package list opens, select your distribution and version to start the download.

- **Ubuntu or Debian** uses a DEB package.
- **Fedora** uses an RPM package.
- **Arch Linux** uses a pacman package.
- **AppImage** runs directly from the downloaded file.

## Install

Open a terminal in the download folder. Replace `FILE` with the downloaded filename.

- Ubuntu or Debian: `sudo apt install ./FILE`
- Fedora: `sudo dnf install ./FILE`
- Arch Linux: `sudo pacman -U ./FILE`
- AppImage: `chmod +x ./FILE && ./FILE`

## Set your shortcut

On GNOME, KDE and other portal desktops, approve the shortcut request and try **Super + Alt + V**. Native Hyprland uses **Ctrl + Super** by default.

Focus an editor before recording. If the shortcut is unavailable, test the microphone using **Record** and **Finish recording** on Home. See [Troubleshooting](troubleshooting.md) for more help.
