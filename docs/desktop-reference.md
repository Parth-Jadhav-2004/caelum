# Caelum desktop reference

For downloads and first dictation, see the [project README](../README.md). Run source and packaging commands below from the repository root.

## Development

Build from `native/` using its pinned Rust toolchain. See [prerequisites, platform setup and isolated replay](gpui-port.md).

```sh
cd native
cargo run --locked --target-dir target/engine --no-default-features --features package --bin caelum-package -- --check
cargo run --locked --target-dir target/engine --no-default-features --features package --bin caelum-package -- --test
```

## Architecture

The [GPUI desktop](architecture.md) owns the window, tray and speech session. Keep user settings and history separate from build output. Pass `--profile` with a temporary directory for every test.

## Distribution packages

The packager writes to `dist/native/`. On Linux append `--distribution=TARGET` after `--test` on the [matching distribution](gpui-port.md). On Windows install NSIS and run from an x64 MSVC developer shell.

Add `--no-portable` to build just the Windows installer or the selected Linux package and skip the extra ZIP or tar.gz and its checksum. CI uses this option. Local builds still produce the portable archive by default.

## Platform limits and acceptance

The recording pill uses layer shell on Hyprland and an overlay on X11 and Windows. Other Wayland sessions use notifications. Undelivered text stays available on Home.

Read [architecture](architecture.md),
[Linux prerequisites](linux.md), and [acceptance checks](acceptance.md).
Hardware recording, real provider uploads, desktop permissions, tray behavior,
suspend/lock, and installation on each distribution require host acceptance testing.
Do not interpret passing mocked tests as production certification.

## Appearance

Choose light, dark or system mode in **Settings → Appearance**. Caelum maps legacy palette settings to the current theme while preserving the saved light or dark preference. The native recording overlay uses its own styling.

## Reliability and release workflow

Pull requests run checks. Candidate builds stay in GitHub Actions until a maintainer selects one for Testing. Stable promotion verifies the same package bytes and signs the update metadata in the release environment. [Release procedure](releasing.md)

Caelum is [MIT licensed](../LICENSE). The packager collects native dependency licenses and notices.

## Dictionary and automatic formatting

Dictionary saves up to 4,000 characters of vocabulary. Online transcription sends
that text to the speech provider as a prompt. Local Whisper uses an initial
prompt. Parakeet uses supported phrases as hotwords. The Cohere, Canary and
Moonshine adapters currently have no decoder hints. **Remember this correction**
in History details previews a phrase such as “sea lum” → “Caelum”.
Caelum applies saved replacements on device after local or online cleanup.
Existing saved rules keep their local-only scope until you enable **Use replacements
for online dictation** in Dictionary.

### Bring your own speech provider

In Cloud setup or **Models → Manage keys**, select Groq, OpenRouter, OpenAI or
**Custom provider**. Enter the API key in the masked field. Caelum checks the
model catalog before saving. This check sends no audio. Practice or dictation
can incur charges from the provider.

OpenRouter defaults to `openai/whisper-large-v3-turbo` and OpenAI to `whisper-1`.
Use **Provider settings** to change the model ID. OpenRouter checks the key
separately from its public speech catalog. A chat-only model cannot transcribe.

For a custom service, enter the HTTPS base URL including its API version,
the exact transcription model ID and your key in the masked API key field.
Caelum assigns the credential name from the base URL and keeps existing
credential names for unchanged endpoints. The service must accept
bearer authentication, list model IDs under `data` at `GET /models` and accept
multipart WAV uploads at `POST /audio/transcriptions` with a JSON `text` result.
A public model list alone cannot prove the key has transcription access.

Changing providers turns off cloud text cleanup. To opt back in, set a cleanup
model under **Provider settings**. Review the destination before saving.

### Online refinement

Online refinement uses one editing policy for clear grammar mistakes, paragraphs,
dictated email structure, casual wording, lists and technical text. A fresh
online profile uses the Groq cleanup model with the same key as transcription.
Clear the cleanup model to skip this request. Existing profiles keep their
provider, model and reasoning effort, including a disabled or omitted cleanup
model. Old style selections are ignored. If refinement fails validation or times
out, Caelum delivers the transcription with any explicit formatting commands.

For automatic list formatting, say a heading and at least two
items, or use clear cues such as “first … second …”. For example, “shopping
list first rice second onion third oil” appears as:

```text
Shopping list:

1. Rice
2. Onion
3. Oil
```

Unordered items, such as a few issues you found, use `- ` bullets. Ordinary
sentences stay prose. This formatting needs no separate setting. With cleanup
off, online transcription does not infer lists. Local dictation uses built-in
rules for clearly enumerated English lists without a text model. You can also say
“new line”, “new paragraph”, or “bullet point” as separate phrases. For
example, “Notes. New paragraph. Bullet point. Rice.” produces a blank line
after “Notes.” followed by `- Rice.`. Commands must stand alone in the
transcript (separated by punctuation or line breaks); “a new line of work”
stays literal.

### On this computer

Switch between **Offline** and **Online** on Home or select an engine card in **Models**. Manage online credentials and provider settings in **Models**. The local
picker includes Parakeet, Cohere Transcribe 2 Nano (528 MB), Cohere Transcribe 2
(2.4 GB, for machines with at least 8 GB RAM), the original Cohere Transcribe,
and Whisper. Use **Show all models** to see additional options. Hardware and
language guide the recommendation; Hindi and other Indian languages are pointed
to Online for now. Downloads are resumable, verified against pinned SHA-256
values, and never start without your action. Choose **Delete** on an inactive installed model to remove its files after confirmation. Switch away from an active model or fallback first.

On Home and History, **Copy transcript** beside Delete copies the full saved entry, including line breaks. Dictation delivery does not use the clipboard.

Local dictations do not upload audio or refinement text. Fallback is **off by
default**. “Use Online instead” explicitly authorizes uploading a dictation only
if a local model is missing or cannot load. Unclear speech is never uploaded. “When you’re offline” can opt into a downloaded model
when Online fails with a connection, timeout, or quota error. Home and history
record the engine actually used. Update checks remain controlled separately.

Existing configs without an engine remain Online. The old `cloud` spelling
migrates to `online`. Retired executable/GGML-path options are ignored on upgrade;
choose a catalog model in Models.

The native package contains the speech runtimes. Download weights explicitly into a disposable profile for testing.

~~~sh
profile=$(mktemp -d)
caelum --profile "$profile" models list
caelum --profile "$profile" models download parakeet-v3
uv run scripts/download-local-fixtures.py "$profile/fixtures"
caelum --profile "$profile" benchmark "$profile/fixtures/manifest.json" \
  --engine local --model parakeet-v3 --threads 4 --repeat 3 \
  --output "$profile/benchmark-results.json"
~~~

The small MIT-licensed Silero voice detector is bundled for offline silence detection.
In a regular Linux profile, models live under `$XDG_DATA_HOME/caelum/models` (normally
`~/.local/share/caelum/models`), with pinned revisions, size/hash checks and receipts.
Interrupt a CLI download and repeat the command to resume. The desktop also has
Pause, Resume and Cancel, a single-download queue, Check files, and confirmed
removal. Use `caelum models verify <id>` for a full hash check or `caelum models
remove <id>` to reclaim space (switch away from it and stop benchmarks first).
`caelum models pin <id>` re-fetches a pinned source and prints file metadata for
review; it never installs files or edits the catalog automatically.

For English on CPU, expand the model list and choose **Miskal EN** (5.9 MB)
or **Miskal EN LM** (7.8 MB including the tokenizer). The LM variant uses
an extra language model to choose words. Select Auto or CPU for either
variant. Both process audio in memory and return text without word timestamps.
Their CLI IDs are `miskal-en` and `miskal-en-lm`.

For **Telegram TinyASR**, open **Models → Local**, expand the list and
choose a language pack. The preview lists the languages in each pack.
For example, `tinyasr-en-ru-uk` covers English, Russian and Ukrainian,
and `tinyasr-hi-mr-ur` covers Hindi, Marathi and Urdu. Run `caelum models list`
to see all 38 packs and their download sizes. Choose Auto or CPU for the device.
With the language set to Auto, detection stays within the selected pack.
Packs that need detection include TinyLID in the download. To use a fixed
language, choose one listed in the pack preview during setup or in
**Settings → Advanced → Language**. For Traditional Chinese, select
**Chinese (Traditional)** with the ZH pack. Weights stay compressed on disk
and audio stays in memory during recognition.

Cloud transcription, including Cloud fallback, receives only the base
language code. For example, TinyASR keeps the Traditional Chinese setting
while Cloud receives `zh`. The Cloud provider determines the output script.
Auto omits the language hint.

Parakeet and TinyASR vocabulary hints use local hotword biasing. Whisper receives the
vocabulary as an initial prompt. Canary, Cohere, Miskal and Moonshine do not use these
hints. Silero skips silence and finds pauses before local decoding. Long recordings
are split at pauses, with maximum windows of 35 seconds for Cohere, 30 seconds
for Whisper, Miskal and TinyASR and 60 seconds for Parakeet. Vocabulary echoes and subtitle boilerplate
are filtered. For known English speech, offline cleanup also removes “um” and “uh”. All languages support
Dictionary replacements without uploading text.

Models offers Auto, GPU and CPU execution and an idle unload
period (five minutes by default; Never keeps the model resident). The base install
includes CPU inference. For Parakeet and other sherpa models, see
[optional NVIDIA setup and platform verification](nvidia.md). GPU mode uses
Vulkan for Cohere Transcribe 2 and Nano and CUDA for Whisper and sherpa models.
Transcribe 2 Auto can use CPU without any GPU setup. Models reports the
loaded device. x86-64 processors without AVX2 are directed to Online before native
runtimes are imported.

Model switches load the candidate before saving the new selection. A failure keeps
the previous selection and engine working. Explicit Online fallback runs only if
a local model is missing or cannot load; unclear speech and decode failures do
not upload audio. History records the engine, model, and selected or detected
language (Auto when an engine cannot report detection).

New downloads record verified file sizes and modified times. Model listings
use these quick checks. Loading a model and **Check files** verify its full SHA-256.
Old receipts receive a one-time verification to populate the cache.
Local inference is serialized; cancellation discards its result, though an
in-progress native decode must finish before the worker can unload.

### Whisper

The native runtime includes the decoder. Download the desired model in Settings before using it offline.

Use the [benchmark procedure](benchmarks.md) for model measurements and the [desktop acceptance checklist](acceptance.md) for release testing.
