# Third-party notices

## Inter Variable — SIL Open Font License 1.1 (OFL-1.1)

Inter is designed by Rasmus Andersson and the Inter Project Authors
(https://github.com/rsms/inter). The font is bundled through
`@fontsource-variable/inter`. Copyright 2016 The Inter Project Authors.

The complete SIL Open Font License 1.1 is distributed in
`public/licenses/Inter-OFL-1.1.txt`, copied to `licenses/Inter-OFL-1.1.txt`
in the built frontend, and included with native application resources.

The website uses [`inter-latin-wght-normal.woff2`](website/fonts/inter-latin-wght-normal.woff2)
from `@fontsource-variable/inter` 5.3.0 for headings and body text. The OFL
permits embedding and redistribution with the copyright notice and license;
both are published alongside the font in [`website/fonts/OFL.txt`](website/fonts/OFL.txt).

## GPUI desktop

The native executable embeds a subset of Inter 4.001 from Google Fonts.
[Font provenance and reproduction](native/assets/README.md) describe the
upright variable face and the retained script coverage. Linux bundles Noto Sans
Regular as a fallback, copyright 2012 Google Inc., under the
[SIL Open Font License 1.1](native/assets/NotoSans-OFL-1.1.txt). Its complete
notice ships in `licenses/NotoSans-OFL-1.1.txt`.

The native distribution contains GPUI and Rust dependencies, Lucide icons
from gpui-kit-assets, the Silero speech detector and the CPU speech runtimes.
The package includes `licenses/dependencies.json` with the resolved Cargo
versions and license text identifiers, `licenses/rust.txt` with the matching
texts, `licenses/speech.txt` with bundled runtime notices and
`licenses/Silero-LICENSE.txt`. The native Whisper adapter uses CTranslate2
directly. Optional device libraries and recognizer weights are separate downloads.

The packaged Whisper feature extractor loads the [OpenBLAS](https://github.com/OpenMathLib/OpenBLAS)
ILP64 library distributed with NumPy 2.5.4. Its OpenBLAS, LAPACK and GCC runtime
notices are included in `licenses/speech.txt` from the original archives.
The Linux build also ships `libgfortran` under GPLv3 with the GCC Runtime
Library Exception and `libquadmath` under LGPL-2.1-or-later. Their license
texts and the exception accompany the package. See the upstream
[libgfortran](https://gcc.gnu.org/git/?p=gcc.git;a=tree;f=libgfortran) and
[libquadmath](https://gcc.gnu.org/git/?p=gcc.git;a=tree;f=libquadmath) sources.
The [archive manifest](native/assets/runtimes.json) and [library digests](native/src/blas.rs)
identify the exact builds.

## Website type and icons

The website redistributes Newsreader under the [SIL Open Font License](website/fonts/Newsreader-LICENSE.txt) and the GitHub mark from Octicons under its [MIT license](website/media/octicons-LICENSE.txt). Both notices ship beside the respective assets.

## Optional local speech runtimes and models

Native packages include sherpa-onnx and transcribe.cpp by default. Local
transcription and the optional Whisper component use these runtimes:

- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx): Apache-2.0.
- [ONNX Runtime](https://onnxruntime.ai/docs/): MIT.
- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and
  [ggml](https://github.com/ggml-org/ggml): MIT. License texts accompany the native wheel.
- [faster-whisper](https://github.com/SYSTRAN/faster-whisper): MIT.
- [CTranslate2](https://github.com/OpenNMT/CTranslate2): MIT.

Speech model weights are not bundled. The catalog records the source, revision,
SHA-256, licence and attribution for every downloadable model:

- Parakeet TDT 0.6B v3 and Parakeet TDT-CTC 110M by NVIDIA,
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
  The quantized ONNX exports are by the sherpa-onnx project; Caelum does not
  modify those files. NVIDIA does not endorse Caelum.
- Cohere Transcribe by Cohere, Apache 2.0.
- Cohere Transcribe 2 and Cohere Transcribe 2 Nano by Cohere, Apache 2.0.
  The Q8_0 GGUF conversions are by handy-computer.
- Whisper by OpenAI, MIT; the catalog uses deepdml's CTranslate2 conversion.
- Parakeet TDT 0.6B v2 and Canary 180M Flash by NVIDIA, CC BY 4.0.
- Distil-Whisper by the Hugging Face team, MIT, based on Whisper by OpenAI;
  Whisper Large v3 uses Systran's CTranslate2 conversion.
- Moonshine Base by Useful Sensors, MIT.

The opt-in fixture downloader retrieves public test recordings, not models,
from pinned sherpa-onnx Hugging Face repositories. The two LibriSpeech samples
and their references are distributed in the upstream
[`test_wavs` directory](https://huggingface.co/csukuangfj/sherpa-onnx-zipformer-en-2023-06-26/tree/11a70a47ec5fd969c17b8d0818681d222a147781/test_wavs).
LibriSpeech audio derives from public-domain LibriVox readings. The third sample
is the pinned Parakeet v2 repository's `test_wavs/0.wav`; that repository declares
CC BY 4.0. Recordings are downloaded only by an explicit developer command,
outside the source tree, and are not included in packages.


## TinyASR — Apache 2.0

Caelum links the [TinyASR Rust library](https://github.com/dkaraush/tinyasr/tree/c2e03f26442ab2e4b9e14c3919a85eede2f86d84)
and includes its Apache 2.0 license in the packaged notices. The
[TinyASR language packs and TinyLID weights](https://huggingface.co/TelegramMessenger/TinyASR)
from Telegram Messenger are downloaded on request under Apache 2.0.
Each pack also downloads [Silero VAD](https://github.com/snakers4/silero-vad)
under the MIT license included below.
[kotib.ai](https://kotib.ai/) collaborated on the Uzbek model.

## Miskal ? Apache 2.0

The native app links the [Miskal inference engine](https://github.com/erayyap/balbal/tree/aad67b72a8c7f1fb7d78c4fb5b1e713cc9007fe1/miskal).
Its [license and notice](native/packaging/cargo/lct-engine.txt) are included in the packaged notices.
The [English model, tokenizer and optional language model](https://huggingface.co/freyavoice/miskal-en)
are downloaded on request under Apache 2.0.

## Silero voice activity detector — MIT

`native/assets/data/silero_vad.onnx` is the Silero detector distributed by
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx).
It is bundled so silence detection never needs a runtime download. Snapshot
retrieved November 17, 2026; SHA-256:
`9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6`.
The upstream [Silero license](https://github.com/snakers4/silero-vad/blob/master/LICENSE)
is included verbatim in `native/assets/data/Silero-LICENSE.txt` and the packaged notices.

## Optional NVIDIA runtime

`caelum install-nvidia` downloads upstream sherpa-onnx, NumPy and NVIDIA CUDA
user-space wheels into a separate environment. The base app does not redistribute
those GPU binaries. Their upstream licenses and notices accompany the installed
wheels; exact versions and wheel digests are in `native/assets/data/nvidia-cu12.txt`.

## Windows WebView2 loader

The Windows desktop uses the MIT-licensed webview2-rs bindings and Microsoft's WebView2 SDK loader. The installer includes the bindings' upstream licenses and the SDK license and notices in `engine/licenses/third-party/cargo/`. Python dependency notices accompany the bundled wheels in `engine/Lib/site-packages/`.
