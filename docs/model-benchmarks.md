# Local model ratings

The info button shows the same two ratings on every computer. Speed compares CPU throughput with Parakeet v2, the fastest package in this run. Accuracy measures English recognition. Hardware, GPU support, language and recording conditions can change the order. The Nano recommendation balances speed, English accuracy, download size and support for 14 languages. It does not change model selection.

| Local model | Total seconds | Word errors | Speed /10 | Accuracy /10 |
| --- | ---: | ---: | ---: | ---: |
| Parakeet v2 | 26.898 | 40 | 10 | 9.7 |
| Parakeet v3 | 27.425 | 63 | 9.9 | 9.6 |
| Cohere Transcribe 2 Nano | 29.314 | 41 | 9.8 | 9.7 |
| Miskal EN | 33.536 | 114 | 9.4 | 9.2 |
| Canary Flash | 43.889 | 49 | 8.6 | 9.7 |
| Miskal EN LM | 61.120 | 102 | 7.6 | 9.3 |
| Whisper Base | 62.524 | 134 | 7.6 | 9.1 |
| Cohere Transcribe (2026) | 66.202 | 26 | 7.4 | 9.8 |
| Cohere Transcribe 2 | 109.572 | 31 | 5.9 | 9.8 |
| Whisper Small | 231.106 | 80 | 3.8 | 9.4 |
| Distil-Whisper | 375.553 | 53 | 2.4 | 9.6 |
| Whisper Large | 942.719 | 72 | 1 | 9.5 |

## Reproduce the comparison

Use the [fixed LibriSpeech selection](../native/tests/fixtures/librispeech.json) prepared by [the corpus script](../scripts/prepare-accuracy-corpus.py). It contains 40 test-clean and 33 test-other clips from 73 speakers, 501.46 seconds and 1,426 reference words. Prepend a duplicate of clip 17 as a warm-up. Run each package separately with an isolated profile and the same manifest.

```sh
caelum --profile "$profile" benchmark "$manifest" --engine local --model "$id" --device cpu --threads 4 --repeat 1 --output "$id.json"
```

Discard the first row. Sum release-to-ready seconds across all remaining clips, excluding model load, cleanup and insertion. Sum raw word edits across clips before dividing by total reference words. Require zero failed or empty outputs. Round to one decimal place.

- Speed uses `clamp(10 + 2 * log2(26.898 / total_seconds), 1, 10)`. Each doubling of time costs two points.
- Accuracy uses `max(0, 10 * (1 - edits / 1426))`.

The December 22, 2026 run used Caelum 0.5.9-rc.13 on Windows with an Intel Core i5-13450HX. The two Miskal packages were measured separately on December 23 on the same machine using the Miskal development build with its optimized decoder. Miskal EN was repeated after a concurrent build finished. Both runs produced 114 edits. These additional timings are provisional until confirmed in a packaged build. Recheck ratings after changing weights or runtime. Omit cloud and unmeasured packages.
