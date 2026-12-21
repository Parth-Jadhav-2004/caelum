<div align="center">

[![Caelum waveform logo above a river valley. Speak freely. Type less. Voice dictation for Windows and Linux.](docs/media/caelum.png)](https://caelum.parthjadhav.dev/)

**Dictate directly into your editor, browser, or terminal with a keyboard shortcut.**

[![Stable release](https://img.shields.io/github/v/release/Parth-Jadhav-2004/caelum)](https://github.com/Parth-Jadhav-2004/caelum/releases/latest) [![Checks](https://github.com/Parth-Jadhav-2004/caelum/actions/workflows/ci.yml/badge.svg?event=pull_request)](https://github.com/Parth-Jadhav-2004/caelum/actions/workflows/ci.yml) [![MIT license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Offline and online speech recognition for **Linux x86-64** and **Windows x64**.

</div>

## Install

<div align="center">

**Download Caelum 0.5.8 for Windows x64 or Linux x86-64**

[![Download Windows x64 (EXE)](docs/media/downloads/windows-x64.svg)](https://github.com/Parth-Jadhav-2004/caelum/releases/download/v0.5.8/caelum-0.5.8-x64-setup.exe) [![Download Linux AppImage](docs/media/downloads/linux.svg)](https://github.com/Parth-Jadhav-2004/caelum/releases/download/v0.5.8/caelum-0.5.8-x86_64.AppImage) [![Download Arch Linux (pkg.tar.zst)](docs/media/downloads/arch-linux.svg)](https://github.com/Parth-Jadhav-2004/caelum/releases/download/v0.5.8/caelum-0.5.8-1-x86_64.pkg.tar.zst)

[![Download Ubuntu 24.04 (DEB)](docs/media/downloads/ubuntu-24.04.svg)](https://github.com/Parth-Jadhav-2004/caelum/releases/download/v0.5.8/caelum_0.5.8-1_ubuntu-24.04_amd64.deb) [![Download Ubuntu 26.04 (DEB)](docs/media/downloads/ubuntu-26.04.svg)](https://github.com/Parth-Jadhav-2004/caelum/releases/download/v0.5.8/caelum_0.5.8-1_ubuntu-26.04_amd64.deb) [![Download Debian 12 (DEB)](docs/media/downloads/debian-12.svg)](https://github.com/Parth-Jadhav-2004/caelum/releases/download/v0.5.8/caelum_0.5.8-1_debian-12_amd64.deb) [![Download Fedora 43 (RPM)](docs/media/downloads/fedora-43.svg)](https://github.com/Parth-Jadhav-2004/caelum/releases/download/v0.5.8/caelum-0.5.8-1.fedora43.x86_64.rpm)

</div>

Choose one package for your system. Before running it, compare its SHA-256 with the **Signed SHA-256** shown for the same version and filename on the [Caelum download page](https://caelum.parthjadhav.dev/). If the signed value is missing or the hashes differ, stop. The Windows installer is unsigned and may trigger SmartScreen. [Verify and install your package](docs/install.md)

Check for updates in **Settings → System**. See how dictation works in the [interactive demo](https://caelum.parthjadhav.dev/#demo).

## First dictation

[![Hold Ctrl + Win to dictate in Slack, Gmail, and Notion. The recording pill disappears on release and the message appears.](docs/media/dictation.gif)](https://caelum.parthjadhav.dev/#demo)

Open Caelum from your app launcher, choose a speech mode, and follow setup to test your microphone and shortcut. Then click where you want to type, hold your shortcut, speak, and release. Keep the field focused until the words appear. In toggle mode, press the shortcut again to finish. [First dictation guide](docs/user-guide.md)

- **Will lists keep their formatting?** Caelum formats clear spoken lists automatically. Supported multiline editors keep the layout.
- **Where is the text if insertion fails?** Open **View transcript** on Home before recording again.

## Choose where speech is processed

| Mode | Setup and data |
| --- | --- |
| **On this computer** | Download a speech model during setup. Local inference needs an AVX2-capable CPU and enough free memory for the model. Online fallback is opt-in. |
| **Online** | Enter your provider key during setup. Your speech provider receives audio and vocabulary hints. With text refinement enabled, your cleanup provider can also receive the transcript. |

## Privacy and history

Caelum holds recordings in memory and saves final transcripts to an unencrypted local history database by default. Turn off **Save dictation history** in **Settings → Privacy & data** to stop saving new entries. The upcoming native desktop inserts directly without using the clipboard. Only **Copy transcript** in History writes saved text to the clipboard. Stable v0.5.8 can use the clipboard for insertion. Unencrypted exports can survive history deletion. [Privacy and retention](docs/privacy.md)

## Help

See [Troubleshooting](docs/troubleshooting.md) for microphone, shortcut and dictation issues, or revisit [First dictation](#first-dictation) for setup.

## Contributing

Try the [Rust and GPUI preview](docs/gpui-port.md) and review the [verification results](docs/gpui-validation.md) for package sizes, speech comparisons and desktop coverage.

[Contribution guide](CONTRIBUTING.md) · [Release notes](CHANGELOG.md) · [Private security reporting](SECURITY.md)

## License

[MIT](LICENSE) © 2026 Caelum contributors
