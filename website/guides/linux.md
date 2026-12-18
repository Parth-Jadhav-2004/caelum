# Install on Linux

Choose a package for your x86-64 distribution or use the portable AppImage on an Ubuntu 24.04-compatible system with WebKitGTK 4.1 and PortAudio. On-device transcription requires AVX2 and enough available memory for the selected model.

## Choose a package

Select **Download Caelum** on the [Caelum homepage](/). Choose the package that matches your distribution and version. If the menu cannot identify your distribution, select it manually.

- **Ubuntu or Debian** uses a DEB package.
- **Fedora** uses an RPM package.
- **Arch Linux** uses a pacman package.
- **AppImage** runs directly from the downloaded file.

## Verify and run

In a terminal, open the download directory and run the following command with the actual package filename.

~~~sh
sha256sum ./PACKAGE_FILENAME
~~~

Compare the result with the signed SHA-256 value in the download dialog. If it matches, run the **Install command** shown for your package. For AppImage, that command makes the file executable and launches it.

## Set your shortcut

On GNOME, KDE and other portal desktops, approve the shortcut request and try **Super + Alt + V**. Native Hyprland uses **Ctrl + Super** by default.

Focus an editor before recording. If the shortcut is unavailable, test the microphone using **Record** and **Finish recording** on Home. See [Troubleshooting](troubleshooting.md) for more help.
