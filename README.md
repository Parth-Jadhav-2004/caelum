# Caelum

Speak into a text field on Linux or Windows. Hold your shortcut, say a sentence, and release to insert it into your editor, browser, or terminal. Formatted lists preserve their layout in supported non-terminal editors; terminal pastes are flattened to a non-submitting line.

[![Stable release](https://img.shields.io/github/v/release/Parth-Jadhav-2004/caelum)](https://github.com/Parth-Jadhav-2004/caelum/releases/latest)
[![MIT license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Linux and Windows x64](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20x64-455a64)](docs/install.md)
[![Download Caelum](https://img.shields.io/badge/download-desktop%20installer-26734d)](https://parth-jadhav-2004.github.io/caelum/#download)

[Download Caelum](https://parth-jadhav-2004.github.io/caelum/#download) · [Install and verify your package](docs/install.md) · [Try the interactive dictation demo](https://parth-jadhav-2004.github.io/caelum/#studio)

![Caelum’s History screen showing a sample sentence in the Linux desktop app](docs/media/history.png)

## Choose where speech is processed

- **On this computer.** Download a speech model during setup, then dictate offline. You can add exact spelling corrections in Dictionary. Online fallback is opt-in.
- **Online.** Your speech provider receives the recording and vocabulary hints. If you enable text refinement, your cleanup provider can also receive the transcript. Setup lets you review these choices and enter your own key.
- **After dictation.** Caelum inserts the finished transcript at the caret in the original editor. If delivery fails, the transcript is available on Home. You can turn off local history in Settings.

## See Dictionary in use

![Adding a Dictionary replacement that changes “sea lum” to “Caelum”](docs/media/correction.gif)

The screenshots and walkthrough use the released Linux app with a disposable profile and an example sentence. [First dictation and Dictionary guide](docs/user-guide.md)

The [Rust and GPUI port](docs/gpui-port.md) is available for testing on this branch. See the [verification results](docs/gpui-validation.md) for package sizes, speech accuracy and desktop coverage.

[Privacy and retention](docs/privacy.md) · [Troubleshooting](docs/troubleshooting.md) · [Release notes](CHANGELOG.md) · [Contributing](CONTRIBUTING.md)
