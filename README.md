<div align="center">

# Caelum

[![Caelum waveform logo above a river valley. Speak freely. Type less. Voice dictation for Windows and Linux.](docs/media/caelum.png)](https://parth-jadhav-2004.github.io/caelum/)

**Dictate directly into your editor, browser, or terminal with a keyboard shortcut.**

[![Stable release](https://img.shields.io/github/v/release/Parth-Jadhav-2004/caelum)](https://github.com/Parth-Jadhav-2004/caelum/releases/latest) [![Checks](https://github.com/Parth-Jadhav-2004/caelum/actions/workflows/ci.yml/badge.svg?event=pull_request)](https://github.com/Parth-Jadhav-2004/caelum/actions/workflows/ci.yml) [![MIT license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Offline and online speech recognition for **Linux x86-64** and **Windows x64**.

</div>

## Install

[Download Caelum](https://parth-jadhav-2004.github.io/caelum/) and choose the Windows installer or the package for your Linux distribution. Before running it, compare its hash with the **Signed SHA-256** shown on the download page. [Verify and install your package](docs/install.md)

Check for updates in **Settings → System**. To try dictation in your browser first, open the [interactive demo](https://parth-jadhav-2004.github.io/caelum/#demo).

## First dictation

Open Caelum from your app launcher, choose a speech mode, and follow setup to test your microphone and shortcut. Then click where you want to type, hold your shortcut, speak, and release. Keep the field focused until the words appear. In toggle mode, press the shortcut again to finish. [First dictation guide](docs/user-guide.md)

- **Will lists keep their formatting?** Caelum formats clear spoken lists automatically. Supported multiline editors keep the layout.
- **Where is the text if insertion fails?** Open **View transcript** on Home before recording again.

## Choose where speech is processed

| Mode | Setup and data |
| --- | --- |
| **On this computer** | Download a speech model during setup. Local inference needs an AVX2-capable CPU and enough free memory for the model. Online fallback is opt-in. |
| **Online** | Enter your provider key during setup. Your speech provider receives audio and vocabulary hints. With text refinement enabled, your cleanup provider can also receive the transcript. |

## See Dictionary in use

If a dictation comes back as `sea lum`, open the entry in History and use **Remember this correction**. Preview and save the replacement so future matches read `Caelum`. [Dictionary guide](docs/user-guide.md#teach-caelum-a-spelling)

![Adding a Dictionary replacement that changes “sea lum” to “Caelum”](docs/media/correction.gif)

![Caelum’s History screen showing a sample sentence in the Linux desktop app](docs/media/history.png)

These captures show the Linux app with a disposable profile. The laptop frame is illustrative.

## Privacy and history

Caelum holds recordings in memory and saves final transcripts to an unencrypted local history database by default. Turn off **Save dictation history** in **Settings → Privacy & data** to stop saving new entries. The native desktop app inserts directly without using the clipboard. Unencrypted exports can survive history deletion. [Privacy and retention](docs/privacy.md)

## Contributing

Try the [Rust and GPUI preview](docs/gpui-port.md) and review the [verification results](docs/gpui-validation.md) for package sizes, speech comparisons and desktop coverage.

[Contribution guide](CONTRIBUTING.md) · [Troubleshooting](docs/troubleshooting.md) · [Release notes](CHANGELOG.md) · [Private security reporting](SECURITY.md)

## License

[MIT](LICENSE) © 2026 Caelum contributors
