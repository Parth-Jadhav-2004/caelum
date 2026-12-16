# GPUI desktop verification

These results apply to the [Rust port](gpui-port.md). The reference for UI and speech behavior is `main` at `e46127c32dff4be1fecfa4c98b76fa3ca4d41f29`. The implementation starts at `dev` commit `1af6d36`. The recording overlay follows the requested exception to the reference. During recording, it contains only the live meter. The reference and replacement ran with separate disposable profiles.

## Windows package and performance

The optimized x64 package at `4289012` contains **212,112,300 bytes** across 32 files, 56.9% smaller than the installed 0.5.9 application and engine measured on this computer (491,728,399 bytes). Both figures exclude profiles, speech weights, optional NVIDIA components, installer bookkeeping and caches. The base contains the executable, inference libraries, CPU and Vulkan backends, and distribution notices. It needs neither the Python environment nor a browser process.

The installer measured 39,708,110 bytes and the ZIP measured 73,806,373 bytes. Both passed archive integrity and SHA-256 checks. Extracting the installer in portable mode yielded the same 32 file hashes as the ZIP and staging directory. A smoke test with a fresh profile and Windows-only search path listed all eleven models. A second run refused to overwrite a nonempty, unrelated directory and left its test file intact. The package is an unsigned development build. A registered installation, signed update and rollback still require the release-host checks.

### Launch and idle measurements

On a Windows 11 laptop with an i5-13450HX, 16 GiB of RAM and an RTX 3050, the following values are medians of six process launches per case. For the welcome screen, the order alternated between builds. Both displayed the same setup step at 1100 × 780 logical pixels, 125% scale, with separate test profiles. The timer stopped when the window painted the expected content. The first reference launch took 3,609 ms and remains in the results. The six native launches ranged from 260 to 318 ms.

| Desktop and fixture | First visible content | Working set | Private commit | Processes |
| --- | ---: | ---: | ---: | ---: |
| Original, welcome | 1,040 ms | 429.9 MiB | 714.6 MiB | 9 |
| GPUI, welcome | 284.5 ms | 68.7 MiB | 62.3 MiB | 1 |
| GPUI, Home with 24 entries | 257.5 ms | 66.5 MiB | 60.6 MiB | 1 |

The original used a release build of `dev` with a distinct application identifier and the installed 0.5.9 engine in a private copy. Process counts include its WebView2 and Python children. Working sets summed over processes can count shared pages more than once. Private commit measures private allocations, some of which may be paged out. Samples were taken about five seconds after the first frame, with no speech model loaded. These are private desktop launch tests with normal filesystem caching, without rebooting or clearing caches between runs. The separate Home result has no paired reference here.

### CPU speech timing

This short timing comparison used the installed 0.5.9 CLI and the optimized native CLI with the same model files, four CPU threads and three public WAVs. Each program ran twice per model, reversing launch order on the second pass. Each process recognized the three recordings three times. The table gives the median after model preparation over all 18 recognitions, the two separate preparation times and the largest measured process working set.

| Model | Build | Audio ready to recognition result | Preparation, first and second passes | Peak working set |
| --- | --- | ---: | ---: | ---: |
| Parakeet 110M | Original | 187.0 ms | 1.70 s, 1.08 s | 442.5 MiB |
| Parakeet 110M | GPUI | 171.5 ms | 0.93 s, 0.86 s | 398.4 MiB |
| Cohere Transcribe 2 Nano | Original | 469.0 ms | 1.55 s, 0.70 s | 767.1 MiB |
| Cohere Transcribe 2 Nano | GPUI | 467.3 ms | 10.39 s, 0.58 s | 726.5 MiB |

Per-clip word error rates agreed, with no failed or empty results. After preparation, the Parakeet median fell by 8.3%. The Nano medians were within 0.4% of one another. The first Nano load took 10.39 seconds in the port, significantly longer than in the reference. The next load took 0.58 seconds. Both results are included. These measurements exclude microphone capture, online cleanup and paste latency. The disk budget and memory needed to run speech models are separate.

### Time after releasing the shortcut

During local-only recording, Caelum starts loading the selected recognizer on its speech worker after 80 ms of activity. The original buffered samples are passed to recognition when recording ends. A prepared recognizer stays available through the recording, even when the configured idle timeout is shorter than the clip.

A separate test ran the 6.625-second, 18-word Parakeet 110M sample six times through the app. It used four CPU threads, a two-second idle timeout and alternating cold and already-loaded starts. The median time from release to result was **187.8 ms** from a cold start and **185.9 ms** with the model already loaded. Before the change, the GPUI build at `08009bd` took 1,115 ms and 1,104 ms respectively. These figures include recognition after release and exclude time spent speaking. The test used recorded audio with delivery disabled.

All six results and two more after lifecycle checks had the same final text as the earlier build. The test verified that short taps, silence and cancellation produced no rows. Changing the device released the old decoder, and switching to a missing model held the recording for retry. Private commit started at 67.8 MiB and fell to 84.7 MiB when the recognizer unloaded. A separate download test rejected damaged weights with the expected byte count and timestamp, retained the previous model, and switched only after verification. Retrying the retained audio then produced the expected 18 words.

## Speech accuracy

### Initial CPU comparison before the Whisper feature fix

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
- With the optimized package, a loopback provider received identical audio bytes and retry decisions on 20 single and chunked tests, including uncertain joins, early and late speech and a transient failure. Both programs made 43 requests. Another 48 refinement cases matched all 93 requests and final words. A provider can still introduce meaning changes that pass both programs’ existing validation.
- Tests against the reference covered 1,668 timestamp joins, 2,451 prompt, Unicode and repetition cases, and 9,228 formatting, cleanup and layout cases. Separate rule-order checks covered equal-length, case-insensitive replacements. The editable order survived saving, deletion, updates and reloading.
- Twelve isolated app replays exercised speech, pauses, silence, numbers, corrections and dictation up to 71.8 seconds. Silence produced no new history entry.

## Data compatibility

Four temporary profiles covered current setup, both values of the retired motion setting and completed setup. Main wrote each profile and a synthetic encrypted key. Rust read, edited and saved settings, progress and the synthetic key. Main then reopened them. Both programs read each other's SQLite entries and exported the same JSONL records. Deletion preserved lifetime totals. A separate recovery test verified the original settings backup byte for byte before continuing to setup.

## Windows desktop checks

The optimized candidate passed 121 Rust tests on Windows, including six provider tests. A later packaging run also passed the new Pacman archive check on Windows. All three packaging tests passed on Debian, including the Unix-only AppImage check. The Windows selection of the original Python suite reported 243 passes, three skips and one failure. The OS denied `CreateWindowStation` for the private clipboard test, so this run cannot confirm that path. No live clipboard or account permissions were changed to work around the restriction.

The comparison covered setup, Home, History, Insights, Dictionary, the seven Settings groups, model management, a collapsed sidebar, dialogs and keyboard navigation, using 11 client widths from 480 through 1366 logical pixels. Checks included the six light/dark and accent combinations, high contrast, old theme names and multilingual text. The 42 palette entries and 70 sampled Home colors matched. Font hinting and wrapping can differ. Crowded settings and recovery rows reflow to keep labels and actions readable.

- Two isolated profiles running concurrently passed 18 control-state checks covering background launch, a second launch, pause, resume, retry, cancel, stale and duplicated gesture tokens, shutdown during recording and a settings reload. These runs used sample audio and no external target.
- On the seven-second idle test with Parakeet 110M, process-private memory went from 69 MiB cold to 316 MiB loaded, then 83 MiB after eviction. The next recording reloaded the model to 320 MiB and returned to 85 MiB. Both recordings gave the same 18 words. The device description updated without input, cancelling saved nothing and the previous recovery text remained readable after eviction.
- The meter showed 13 bars and no symbols. All 30 hit probes in ordinary and high contrast mode reached the underlying test window. The indicator disappeared after processing. The six tray entries and four icon variants were checked independently of the user's tray.
- Disposable settings and storage failures exercised retry, recovery, failed saves and successful repairs. Synthetic update state and credential-status fixtures exercised notices and navigation without installing anything or changing a real key.

## Linux packages

The 64-bit Linux staging tree contained 37 files and 277,324,534 bytes of code, native dependencies, launcher assets and notices. All formats used the same stripped x86-64 executable from `4289012` (SHA-256 `8e8a722bd14b229f4e4631303e03fed5c0cc90d6650b6f99b3d3192d19541cb7`). The Windows checkout initially supplied carriage returns in the desktop entry. `desktop-file-validate` caught this before the AppImage build. The replacement uses the LF-only entry from Git. Commit `4dc501a` preserves that line ending in Windows checkouts. Checks against the first archive verified that no other payload file changed.

These tests used disposable x86-64 QEMU guests with software CPU emulation. Xvfb and nested Wayland compositors exercise window creation, rendering and input paths with virtual devices. Guest timings do not represent native Linux performance.

The Debian 12, Ubuntu 24.04 and Ubuntu 26.04 packages installed through APT in independent, fresh userspaces. The two Ubuntu distributions produced the same package bytes. Each installed tree matched the 37 files and four symbolic links. All three passed launcher validation, opened setup on X11 and Wayland, and completed a native purge. On Debian, the purge removed all 41 package-owned files and links while retaining the 23 files in the isolated user profile. The first Ubuntu attempts exposed unsafe permissions from copying a model receipt through NTFS. Recopying the fixtures with owner-only access fixed both runs. The application’s file checks were unchanged.

The offline test used Parakeet 110M on CPU with a 6.625 s public recording. It checked both the raw and the final 18 words, word timings, HTTP calls and uploaded bytes. Executing the benchmark exercises local recognition and cleanup. It does not test global shortcut registration, capture or insertion into another application.

Wayland testing requires an input seat. A headless Weston server that supplied no `wl_seat` caused a GPUI initialization panic. With input support on the nested compositor, both Ubuntu sessions created native Wayland surfaces with content. Debian's native surface also responded to Tab and displayed a focus ring.

The portable tarball and AppImage ran on a fresh Debian 12 guest without a system Caelum package. [The offline package check](../scripts/smoke-native-linux.sh) opened each through its normal launcher. Both setup captures showed the same complete 1024 × 722 view, control requests succeeded, and shutdown completed. Each run returned 18 word timings, zero raw and final word errors, and zero HTTP requests or uploads. The AppImage used a direct FUSE mount for these checks. The alternate extraction path also reported the right version. Comparing the unpacked files with the staging tree confirmed the executable and library bytes. The [pinned Type 2 runtime](../native/assets/runtimes.json) matched outside the builder's 16-byte embedded digest field. The root thumbnail uses Caelum's 128 px PNG and the system launcher keeps its scalable icon.

### Linux follow-up on the working tree based on `dd2c407`

These runs used x86-64 Linux, public LibriSpeech audio, synthetic speech and private test profiles. The packages are local development builds. The earlier measurements above describe a different build.

**Desktop and recovery.** On X11 with system fonts hidden, the history export warning stayed readable after the pointer rested over the menu. A damaged installed model could be checked again after restoring its files offline. The damaged copy stayed unavailable for use or removal. Two restarts preserved a partial download and the pending model selection without opening a network connection. Cancelling cleared both and kept the active model. Separate tests exercised backup before setup, recovery from unreadable history, save errors through a subsequent successful save, focus restoration on cancelled confirmations and keyboard scrolling in Settings.

**System integration.** A disposable Debian guest ran the Linux adapter in a dedicated session with a private GTK editor, Xvfb, AT-SPI and a synthetic PulseAudio input. Both 16 kHz mono and 48 kHz stereo reached the original field. Moving focus during capture left both fields and the clipboard unchanged and retained the result. Test D-Bus peers exercised tray actions, media pause and resume, shortcut reassignment, duplicate and foreign signals, and loss of permission during recording. Physical shortcuts, a real portal prompt, microphone hardware and compositor-specific delivery still need desktop testing.

**Speech.** The reference used the locked Python environment and source at `e46127c`. Both sides used the same weights and the same 73 verified clips from test-clean and test-other. With the original Linux Sherpa library, Parakeet 110M differed on ten clips, including four word changes. Substituting only the publisher's same-version C API library from the manylinux wheel resolved all ten. The packaged ONNX Runtime library retained its previous hash.

On this x86-64-v4 CPU, NumPy 2.5.4 used the Intel SVML float32 logarithm. The earlier Rust implementation differed on 2,805,127 of 6,425,856 normalized Whisper feature values. After matching the reference's rounding, every normalized value matched bit for bit. This comparison covers the CPU path on this host. Windows, GPU and other CPU dispatch paths need separate evidence.

Distil-Whisper large v3.5 previously differed on 19 clips in this Linux run, including three regressions against the labels. The corrected run matched all 73 raw and final results, including the three disputed examples in the earlier CPU comparison. Both implementations made 56 word edits against the 1,426 reference words.

Across the eight completed model runs, all 584 raw and final comparisons matched, with no HTTP requests or audio uploads. Parakeet 110M, v2 and v3, Canary 180M, Moonshine Base, Distil-Whisper large v3.5 and Cohere Transcribe 2 Nano used four threads. Cohere Transcribe 2 used one thread on both sides in a network-isolated User-Mode Linux guest with 9 GiB configured. The original Cohere Transcribe run encountered a guest memory error. The comparison stopped before Whisper Turbo and Whisper large v3 had complete results. The two historical Turbo losses remain unverified on this build.

**Packages.** The updated Debian 12 build staged 38 files (278,119,475 bytes) and four symbolic links. The stripped executable's SHA-256 was `a915e9ed58c2840e2b56615d0c3d98ff1a571141a29754ae52a30fcf8a1cd0f0`. With a fixed `SOURCE_DATE_EPOCH`, all six packaging targets produced an identical portable tarball and stripped executable. The two Ubuntu packages were byte-identical. APT installed the Debian 12, Ubuntu 24.04 and Ubuntu 26.04 packages into separate clean userspaces with Mesa drivers requested explicitly. Debian and Ubuntu 24.04 had no system fonts. All three rendered setup and moved keyboard focus on Xvfb and nested Weston. Each replay returned the expected 18 words and timings with networking disabled. Purge removed all 42 package files and links and preserved the hashes of 13 profile files in each case.

A separate install of an earlier build on Fedora 43 exposed a missing Wayland EGL dependency with weak dependencies disabled. After the dependency fix, the development RPM and Arch package passed the same two display checks, offline replay and native removal in fresh userspaces. Those installation runs preceded the Whisper and archive changes. The rebuilt RPM and Arch archives passed extraction checks against the final staged files, links and modes.

The portable tarball ran with and without system fonts. The AppImage ran through FUSE and extraction with system fonts hidden. All four setup captures matched pixel for pixel at 1024 × 722. Offline replay returned 18 word timings with no raw or final word errors and no uploads. The extracted payload matched staging, including permissions in the SquashFS image. The Type 2 runtime matched its pin outside the 16-byte digest field.

## Desktop acceptance

Use [the acceptance checklist](acceptance.md) before replacing the published desktop builds. The comparison used public and synthetic audio, local mock servers and isolated windows. It did not exercise personal history, credentials, microphones, system login registration, external providers or a signed update installation.
