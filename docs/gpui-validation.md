# GPUI desktop verification

These results apply to the [Rust port](gpui-port.md). The reference for UI and speech behavior is `main` at `e46127c32dff4be1fecfa4c98b76fa3ca4d41f29`. The implementation starts at `dev` commit `1af6d36`. The recording overlay follows the requested exception to the reference. During recording, it contains only the live meter. The reference and replacement ran with separate disposable profiles.

## Windows package and performance

The optimized x64 package at `08009bd` contains **212,211,666 bytes** across 32 files, 56.8% smaller than the installed 0.5.9 application and engine measured on this computer (491,728,399 bytes). Both figures exclude profiles, speech weights, optional NVIDIA components, installer bookkeeping and caches. The base contains the executable, inference libraries, CPU and Vulkan backends, and distribution notices. It needs neither the Python environment nor a browser process.

The installer measured 39,736,999 bytes and the ZIP measured 73,841,780 bytes. Both passed archive integrity and SHA-256 checks. Extracting the installer in portable mode yielded the same 32 file hashes as the ZIP and staging directory. A smoke test with a fresh profile and Windows-only search path listed all eleven models. A second run refused to overwrite a nonempty, unrelated directory and left its test file intact. The package is an unsigned development build. A registered installation, signed update and rollback still require the release-host checks.

### Launch and idle measurements

On a Windows 11 laptop with an i5-13450HX, 16 GiB of RAM and an RTX 3050, the following values are medians of six process launches per case. For the welcome screen, the order alternated between builds. Both displayed the same setup step at 1100 × 780 logical pixels, 125% scale, with separate test profiles. The timer stopped when the window painted the expected content. The first reference launch took 4,939 ms and remains in the results. The six native launches ranged from 225 to 257 ms.

| Desktop and fixture | First visible content | Working set | Private commit | Processes |
| --- | ---: | ---: | ---: | ---: |
| Original, welcome | 1,075 ms | 430.4 MiB | 711.9 MiB | 9 |
| GPUI, welcome | 251 ms | 68.7 MiB | 62.4 MiB | 1 |
| GPUI, Home with 24 entries | 228 ms | 66.0 MiB | 60.5 MiB | 1 |

The original used a release build of `dev` with a distinct application identifier and the installed 0.5.9 engine in a private copy. Process counts include its WebView2 and Python children. Working sets summed over processes can count shared pages more than once. Private commit measures private allocations, some of which may be paged out. Samples were taken about five seconds after the first frame, with no speech model loaded. These are private desktop launch tests with normal filesystem caching, without rebooting or clearing caches between runs. The separate Home result has no paired reference here.

### CPU speech timing

This short timing comparison used the installed 0.5.9 CLI and the optimized native CLI with the same model files, four CPU threads and three public WAVs. Each program ran twice per model, reversing launch order on the second pass. Each process recognized the three recordings three times. The table gives the median after model preparation over all 18 recognitions, the two separate preparation times and the largest measured process working set.

| Model | Build | Audio ready to recognition result | Preparation, first and second passes | Peak working set |
| --- | --- | ---: | ---: | ---: |
| Parakeet 110M | Original | 164.5 ms | 1.70 s, 1.08 s | 441 MiB |
| Parakeet 110M | GPUI | 142.6 ms | 1.48 s, 0.85 s | 409 MiB |
| Cohere Transcribe 2 Nano | Original | 492.0 ms | 3.92 s, 0.66 s | 768 MiB |
| Cohere Transcribe 2 Nano | GPUI | 447.0 ms | 3.07 s, 0.54 s | 735 MiB |

Per-clip word error rates agreed, with no failed or empty results. The two medians fell by about 13% and 9%, respectively. Preparation time varied with filesystem caching. These measurements exclude microphone capture, online cleanup and paste latency. The disk budget and memory needed to run speech models are separate.

## Speech accuracy

**The first full CPU comparison found five cases with additional errors.** A lower total error count does not resolve an individual loss. Keep the original run and repeat any disputed utterance on both programs. Record the runtime, model receipt, device, thread count and clip order. Compare raw decoding first, then the final words after formatting, validation and replacements.

The test used one public [LibriSpeech](https://www.openslr.org/12/) recording per speaker, 40 from test-clean and 33 from test-other, totaling 501.46 seconds and 1,426 reference words. The [fixed selection](../native/tests/fixtures/librispeech.json) and [reproduction steps](gpui-port.md#check-recognition-independently-of-delivery) allow offline reruns. Each row used the same verified weights, a blank vocabulary and language setting, CPU, four threads and one pass over 73 clips. Error counts are the total word insertions, deletions and substitutions. “Same” counts pairs with identical normalized words. A change with the same edit count is a tie.

| Model | Main errors | Rust errors | Same | Better | Tied change | Worse |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Parakeet 110M | 63 | 63 | 73 | 0 | 0 | 0 |
| Parakeet v2 | 40 | 40 | 73 | 0 | 0 | 0 |
| Parakeet v3 | 63 | 63 | 73 | 0 | 0 | 0 |
| Canary 180M | 49 | 49 | 73 | 0 | 0 | 0 |
| Moonshine Base | 90 | 90 | 73 | 0 | 0 | 0 |
| Cohere Transcribe 2 Nano | 41 | 41 | 73 | 0 | 0 | 0 |
| Cohere Transcribe 2 | 31 | 31 | 73 | 0 | 0 | 0 |
| Cohere Transcribe | 26 | 26 | 73 | 0 | 0 | 0 |
| Distil Large v3.5 | 56 | 53 | 64 | 4 | 2 | 3 |
| Whisper Turbo | 51 | 48 | 68 | 3 | 0 | 2 |
| Whisper Large v3 | 72 | 72 | 72 | 0 | 1 | 0 |
| **Total across 803 pairs** | **582** | **576** | **788** | **7** | **3** | **5** |

The eight non-Whisper engines produced byte-identical raw and final text for all 584 pairs. For Whisper, the five worse results were present before cleanup. The total across all engines counts each reference word eleven times. These English, prerecorded tests do not measure live capture, multilingual speech, personal names, changing network services or other devices.

| Model | Public recording | Main errors | Rust errors |
| --- | --- | ---: | ---: |
| Distil Large v3.5 | `test-clean-7176-92135-0006` | 1 | 2 |
| Distil Large v3.5 | `test-other-6432-63723-0048` | 0 | 2 |
| Distil Large v3.5 | `test-clean-1284-1180-0018` | 0 | 1 |
| Whisper Turbo | `test-other-3331-159609-0003` | 0 | 1 |
| Whisper Turbo | `test-clean-1188-133604-0018` | 0 | 1 |

The last Turbo case lost its final word, “art”. The other Turbo case was an internal substitution. Repeating the original Distil reference alone on the first 16 recordings changed four scores. Speaker 4198 went from 3 to 2 edits, 3729 from 2 to 3, 61 from 3 to 4 and 367 from 0 to 2. Compare both sides again before attributing a change to the port.

A separate repeatability check used the three disputed Distil clips and three controls. Both apps used one and four CPU threads. Each thread count had two fresh processes and three passes per process, rotating the starting clip. All 36 repeats of the three disputed clips agreed in raw and final words. Main and Rust both scored 2 errors on speaker 6432, 2 on 7176 and 1 on 1284 each time. Across all 72 comparisons, 60 matched exactly and one control improved in all 12 passes. No repeat worsened, and the original decoder never used temperature fallback. These repeats do not replace the initial comparison.

### Whisper features and the missing final word

The two Turbo losses changed with the spectrogram input. A controlled replay passed the same stored features to the original CTranslate2 4.9.0 Python binding, the 4.9.2 Python binding and the 4.9.2 Rust binding. For a fixed input the selected tokens and seek steps agreed on all three. With the original features, all three decoded both disputed Turbo clips without an error, including “art”. With the initial Rust features, all three reproduced both errors. On a control clip, the original features produced one error and the initial Rust features produced none. Preserving the reference operations also preserves their limitations.

All 7,479,264 audio samples entering feature extraction matched. Of 5,989,248 normalized values, 7,972 initially differed by at most 1.1921 × 10⁻⁷. The difference came from float32 summation order in the mel filter multiplication. The packaged build now uses the same OpenBLAS projection. Checks on Windows matched all 5,989,248 reference values bit for bit, plus 2,822,784 values across 36 synthetic inputs and 1,092 padding windows. The checks included silence, noise, impulses and recording boundaries. Numeric equality on this CPU does not establish recognition equality on other hardware.

### Windows GPU comparison

On an RTX 3050, the first 16 recordings from the same manifest gave **176 out of 176 matching word sequences** across the eleven models, both before and after formatting. Main and Rust each had 145 edits on 3,333 reference words. There were no worse recordings. At both stages 175 pairs matched byte for byte. Moonshine Base differed in presentation on `test-other-2033-164916-0000`, with zero word errors on either side.

The two Cohere Transcribe 2 variants ran on Vulkan. The other nine ran on CUDA. The test selected GPU explicitly, disabled fallback and verified the runtime in use. On the reference side, a diagnostic ONNX Runtime log callback exposed actual placement records for the existing Sherpa placement check. A process-local Windows executable-extension setting let the original Whisper loader find the isolated CUDA libraries. The Rust runs used the application's own worker and runtime checks. No test sent audio to an external service.

The first attempt to load Whisper Large v3 in Rust ended before decoding while available system memory dipped below the model’s 4 GiB check. The isolated retry started with over 5 GiB free and matched all 16 texts. The worker now reports the memory requirement separately from corrupt files or a failed device initialization. The GPU sample covers one machine and a subset of the CPU corpus.

### Capture and processing checks

- With the same 16 kHz input, the main capture callback and native buffer agreed on PCM and active-frame counts across the 73 recordings. Fragmented input and whole-clip silence checks matched on 5,002 decisions over 82 input variants. A 44.1 or 48 kHz device can change a transcription during resampling. Prefer the original 16 kHz mono signed-16 input where the device offers it.
- Silero detected the same 630 spans and 675 packed windows in 193 cases. The pause packer matched 30,150 generated and boundary cases at 30, 35 and 60 seconds.
- A loopback provider received identical audio bytes and retry decisions on 20 single and chunked tests, including uncertain joins, early and late speech and a transient failure. Both programs made 43 requests. Another 48 refinement cases matched all 93 requests and final words. A provider can still introduce meaning changes that pass both programs’ existing validation.
- Tests against the reference covered 1,668 timestamp joins, 2,451 prompt, Unicode and repetition cases, and 9,228 formatting, cleanup and layout cases. Separate rule-order checks covered equal-length, case-insensitive replacements. The editable order survived saving, deletion, updates and reloading.
- Twelve isolated app replays exercised speech, pauses, silence, numbers, corrections and dictation up to 71.8 seconds. Silence produced no new history entry.

## Data compatibility

Four temporary profiles covered current setup, both values of the retired motion setting and completed setup. Main wrote each profile and a synthetic encrypted key. Rust read, edited and saved settings, progress and the synthetic key. Main then reopened them. Both programs read each other's SQLite entries and exported the same JSONL records. Deletion preserved lifetime totals. A separate recovery test verified the original settings backup byte for byte before continuing to setup.

## Windows desktop checks

The comparison covered setup, Home, History, Insights, Dictionary, the seven Settings groups, model management, a collapsed sidebar, dialogs and keyboard navigation, using 11 client widths from 480 through 1366 logical pixels. Checks included the six light/dark and accent combinations, high contrast, old theme names and multilingual text. The 42 palette entries and 70 sampled Home colors matched. Font hinting and wrapping can differ. Crowded settings and recovery rows reflow to keep labels and actions readable.

- Two isolated profiles running concurrently passed 18 control-state checks covering background launch, a second launch, pause, resume, retry, cancel, stale and duplicated gesture tokens, shutdown during recording and a settings reload. These runs used sample audio and no external target.
- On the seven-second idle test with Parakeet 110M, process-private memory went from 69 MiB cold to 316 MiB loaded, then 83 MiB after eviction. The next recording reloaded the model to 320 MiB and returned to 85 MiB. Both recordings gave the same 18 words. The device description updated without input, cancelling saved nothing and the previous recovery text remained readable after eviction.
- The meter showed 13 bars and no symbols. All 30 hit probes in ordinary and high contrast mode reached the underlying test window. The indicator disappeared after processing. The six tray entries and four icon variants were checked independently of the user's tray.
- Disposable settings and storage failures exercised retry, recovery, failed saves and successful repairs. Synthetic update state and credential-status fixtures exercised notices and navigation without installing anything or changing a real key.

## Desktop acceptance

Use [the acceptance checklist](acceptance.md) before replacing the published desktop builds. The comparison used public and synthetic audio, local mock servers and isolated windows. It did not exercise personal history, credentials, microphones, system login registration, external providers or a signed update installation.
