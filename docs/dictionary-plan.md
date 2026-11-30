# Dictionary improvement plan

All three phases are implemented. The benchmark used generated speech and live models. The delivery and desktop regression suites use synthetic transcripts, mocked provider responses and simulated insertion.

## 1. Recognition and refinement baseline

On November 30, 2026, at baseline commit `2475002` on the automatic-refinement development branch, we synthesized six English clips with eSpeak NG 1.52.0, voice `en-us`, at 155 words per minute. Each engine decoded the identical 16 kHz mono PCM clips twice per condition, first with an empty vocabulary and then with `Caelum, PyTorch`. Each row below represents 12 decodes. Personal vocabulary, replacement rules, recordings and History were excluded. [Synthetic material and reference text](../scripts/make-dictionary-corpus.py) · [Per-run scores and timings](dictionary-benchmark.csv)

| Recognition engine | Hints | Exact spellings / 6 | Code literals / 4 | Unintended hints / 6 checks | Raw recognition p95 | Text ready p95 | Cleanup fallbacks |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Groq Whisper large v3 turbo | Off | 2 | 0 | 0 | 315 ms | 1,339 ms | 4/12 |
| Groq Whisper large v3 turbo | On | 2 | 0 | 0 | 3,247 ms | 3,802 ms | 11/12 |
| Local Parakeet v3 | Off | 4 | 0 | 0 | 348 ms | 348 ms | n/a |
| Local Parakeet v3 | On | 4 | 0 | 0 | 416 ms | 416 ms | n/a |
| Local Whisper turbo | Off | 4 | 0 | 0 | 3,693 ms | 3,693 ms | n/a |
| Local Whisper turbo | On | 6 | 0 | 0 | 6,603 ms | 6,603 ms | n/a |

- The scorer checked case-sensitive reference substrings, including literal whitespace for code, and case-insensitive unwanted hint substrings. Three clips tested exact case and spelling of “Caelum” and “PyTorch,” including prose about reading code. Groq gained “Caelum” and lost “PyTorch” in that prose with hints enabled. Local Whisper gained “Caelum” and retained both PyTorch spellings. The ordinary sentence and “pine torch” near-miss produced zero unwanted hint substitutions. The final clip tested a colon and an indented Python return expression. None of the audio runs produced either code literal.
- Online refinement used Groq `openai/gpt-oss-20b` with the shipping 1.8-second deadline. The final literal scores equalled the raw scores in both conditions. With hints off, four edits returned unrefined text. With hints on, ten refinement requests hit rate limits and one other edit returned unrefined text. There were also four STT retries in the hinted block. Cleanup p95 was 1,148 ms off and 578 ms on, including failed attempts. The fixed block order, rate limits and small sample prevent attributing latency or refinement differences to hints.
- To isolate refinement from recognition, we also passed the exact synthetic multiline code and the PyTorch prose reference directly to the same live cleanup model, once per vocabulary condition. All four outputs passed validation and matched the input exactly, including indentation and punctuation. Code cleanup took 593/566 ms and prose took 457/492 ms (off/on). These calls contained only the refinement prompt and transcript.
- Local runs used the installed catalog models on an Intel i5-13450HX, four CPU threads, Python 3.14.8, sherpa-onnx 2.0.1 and faster-whisper 1.2.1 with CTranslate2 4.9.0. Each condition loaded its model once. Times include the first decode and exclude model load. The local runner measures recognition alone. Online text-ready time includes recognition, retries and cleanup. All 72 decodes completed. Physical release, microphone capture, visible insertion, other model families and human-speaker accuracy were outside this measurement.

To reproduce, generate the corpus with `python scripts/make-dictionary-corpus.py /tmp/dictionary-clips`. Use two separate TOML files containing `stt.language = "en"`, the vocabulary above or an empty string, and `cleanup.model = "openai/gpt-oss-20b"`. Use an empty replacement map. For a timing comparison using the original refinement prompt, use the automatic-refinement baseline. The dev branch uses the selected writing style. The online command uploads the synthetic WAVs to the configured provider. Run each command for both files with separate output paths. [Benchmark procedure](benchmarks.md)

```bash
caelum --config off.toml benchmark /tmp/dictionary-clips/manifest.json --single-only --repeat 2 --output online-off.json
caelum --config off.toml benchmark /tmp/dictionary-clips/manifest.json --engine local --model parakeet-v3 --threads 4 --repeat 2 --output parakeet-off.json
caelum --config off.toml benchmark /tmp/dictionary-clips/manifest.json --engine local --model whisper-turbo --threads 4 --repeat 2 --output whisper-off.json
```

## 2. On-device corrections after either engine

The final text passes through one case-insensitive, whole-phrase replacement pass on device. Longer matches take precedence, every occurrence can match and replacement values are literal. Empty values remove a phrase. If cleanup removes the entire result, Caelum skips insertion, clipboard and History. The engine that produced the transcript determines the scope, including after fallback. Online refinement, transcription-only mode and failed refinement all use the same matcher. [Matcher](../python/caelum/dictionary.py) · [Provider tests](../tests/test_providers.py)

Fresh profiles use replacements after either engine. Profiles with saved replacements and no scope setting keep their local-only behavior until the user enables **Use replacements for online dictation** in Dictionary. The switch explains that it affects every saved rule. Online speech requests can include vocabulary. Both provider requests exclude the replacement map. [Migration](../python/caelum/config.py) · [Settings tests](../src/features/settings.test.tsx)

## 3. Remember this correction

Open **Remember this correction** on Home after a finished dictation, or open an entry’s details in History. Narrow the prefilled heard phrase, enter the intended spelling and review the matches in the sample before saving. The preview uses the delivery matcher, including existing rules. Saving writes a Dictionary entry for future dictations. History keeps the originally delivered text. With History disabled, Home retrieves the latest result from service memory on demand. Dictionary describes the selected engine’s vocabulary support and the configured fallback’s support. [Editor](../src/components/remember-correction.tsx) · [Delivery regressions](../tests/test_orchestrator.py) · [Desktop workflow tests](../src/features/dashboard.test.tsx)

## Verification

The Python and desktop UI suites cover saving a correction from Home and History, showing a preview before confirmation, preserving old scope, both fallback directions, rejected and timed-out edits, and history-disabled insertion. The transport suite exercises the desktop IPC bridge. A separate local smoke run decoded the first three synthetic clips on all nine installed catalog models. Whisper Large v3 hit the available-memory check in the combined run and passed in a separate process. These smoke runs checked for successful nonempty output.

## Research background

Wispr Flow supports preferred spellings and specific misspellings. Superwhisper documents reviewing proposed corrections before applying them. Both informed the correction workflow. [Wispr Flow Dictionary](https://docs.wisprflow.ai/articles/9639977157-view-shared-dictionary-words-and-snippets-in-the-admin-portal) · [Superwhisper vocabulary workflow](https://superwhisper.com/blog/cli-mcp)
