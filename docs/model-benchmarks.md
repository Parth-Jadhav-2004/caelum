# Model preview measurements

The Models preview compares three local Whisper packages on one synthetic English sample. All three recognized every word on this short clip. That tie says little about real conversations, background noise or other languages.

| Package | Download bytes | Median seconds | Peak working set (MiB) | Word errors / words |
| --- | ---: | ---: | ---: | ---: |
| Whisper Base | 147,882,941 | 0.616 | 316 | 0 / 19 |
| Whisper Small | 486,212,372 | 1.903 | 692 | 0 / 19 |
| Whisper Large v3 | 3,090,835,702 | 8.134 | 3,269 | 0 / 19 |

On December 18, 2026, we used the [catalog](../native/assets/model_catalog.json) files on Windows with an Intel Core i5-13450HX. Microsoft David Desktop synthesized two English sentences about meeting notes and a budget at its default rate. The 6.923-second mono clip was linearly resampled to 16 kHz. No microphone, network inference or provider key was used.

Each model ran in a fresh Python 3.12 process with faster-whisper and CTranslate2, four CPU threads, INT8 compute, English forced, beam size one and temperature zero. After one warm-up, we timed three complete transcriptions of the in-memory waveform and took the median. Memory includes the Python process and model loading. These measurements exclude application startup, the native audio pipeline and model download.

Speed uses the fastest median divided by the model median. Accuracy uses one minus word error rate, floored at zero. Word error rate counts substitutions, deletions and insertions divided by reference words after lowercasing and removing punctuation. Longer bars indicate better results on this sample. Other engines and hosted models show **Not measured** until tested under comparable conditions. Recheck these values whenever a measured package changes.
