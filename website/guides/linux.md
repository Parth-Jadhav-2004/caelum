# Install on Linux

Choose a package for your x86-64 distribution or use the portable AppImage. {{appImage}} On-device transcription requires AVX2 and enough available memory for the selected model.

## Choose a package

Check the distribution and version on the [Caelum homepage](/). If you see **Choose a download**, select your package first. Select **Download Caelum** to start the download.

- **Ubuntu or Debian** uses a DEB package.
- **Fedora** uses an RPM package.
- **Arch Linux** uses a pacman package.
- **AppImage** runs directly from the downloaded file.

## Verify and run

In a terminal, open the download directory and run the following command with the actual package filename.

~~~sh
sha256sum ./PACKAGE_FILENAME
~~~

Compare the result with the signed SHA-256 value under **All packages and checksums**. If it matches, run the **Install command** shown for your package. For AppImage, that command makes the file executable and launches it.

## Set your shortcut

On GNOME, KDE and other portal desktops, approve the shortcut request and try **Super + Alt + V**. Native Hyprland uses **Ctrl + Super** by default.

Focus an editor before recording. If the shortcut is unavailable, test the microphone using **Record** and **Finish recording** on Home. See [Troubleshooting](troubleshooting.md) for more help.
