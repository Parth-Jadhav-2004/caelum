# Dictionary improvement plan

## What works today

A vocabulary entry like “PyTorch” gives the recognizer a spelling to consider. Caelum includes the vocabulary in online transcription requests. Local Whisper receives it as an initial prompt. Parakeet decodes with supported hotwords. Its tokenizer can discard characters or phrases it cannot represent. Cohere, Canary and Moonshine currently receive no decoder hints. See the [provider](../python/caelum/providers.py) and [local adapters](../python/caelum/sherpa_stt.py).

A replacement like “sea lum” → “Caelum” runs on recognized local text. The matcher gives longer phrases precedence, matches case-insensitively at word boundaries and applies each match once. An empty value removes the phrase. A saved replacement currently has no effect on online results, even with a cleanup model enabled.

Wispr Flow lets users save both a preferred spelling and a specific misspelling to correct. It also identifies words learned from corrections. Superwhisper supports vocabulary and replacements, and documents a workflow for reviewing proposed corrections before applying them. These are good precedents for making repeated corrections easy to save. [Wispr Flow Dictionary](https://docs.wisprflow.ai/articles/9639977157-view-shared-dictionary-words-and-snippets-in-the-admin-portal) · [Superwhisper vocabulary workflow](https://superwhisper.com/blog/cli-mcp)

## Proposed order of work

1. **Measure recognition and refinement separately.** Use the existing benchmark runner on a small consented corpus with names, identifiers, ordinary speech and near-misses. Run the same clips with vocabulary on and off. Record exact spelling, unintended substitutions, cleanup fallback rate and p95 time to text. Include prose that mentions code and code with significant punctuation or indentation. This gives the team a baseline for deciding which engines benefit from hints and how often online refinement finishes inside its deadline. [Benchmark procedure](benchmarks.md)
2. **Make exact corrections available after either engine.** Extract the existing single-pass replacement matcher. Apply it on device once to the final text before insertion and history, including transcription-only results and refinement failures. Keep stored replacement values out of provider requests. Tell existing users about the expanded scope before applying their previously local-only rules online. Verify overlapping phrases, repeated mentions, empty results, technical identifiers and both fallback directions.
3. **Let people fix recurring errors where they see them.** Add a “Remember this correction” action to the finished transcript and History. Prefill the heard phrase, let the user confirm the intended spelling and show a preview of the next match. Show which hints the active engine supports in Dictionary. Test the full path from correcting “sea lum” once to the next insertion of “Caelum”, including with history saving disabled.
