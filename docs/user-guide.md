# Dictate your first sentence

1. Open Caelum and choose **On this computer** or **Online**. For local dictation, pick a model for your language and download it. Local inference on x86-64 needs AVX2 and enough free memory for the model. For online dictation, enter your provider key.
2. Select your microphone and run the local mic test. Set your shortcut and try **Practice**. Online practice asks before uploading audio.
3. Click in your editor, browser input or terminal prompt. Hold the configured shortcut, dictate, then release it. Keep the same field focused until your words appear. In toggle mode, press the shortcut again to finish.

Lists keep their bullets, tabs and line breaks in supported non-terminal editors. Caelum tries direct text insertion first. On native Hyprland, Windows and X11 it can use the system clipboard to paste formatted text into a supported target. Before automatically pasting into a recognized terminal, Caelum replaces line, paragraph and tab separators with spaces and rejects other controls, so pasted text cannot submit a command. **Settings → Privacy & data → Paste formatted dictation** controls this clipboard use independently of automatic copying. With both switches off, dictation stays off the clipboard. On other Wayland desktops, direct insertion requires an accessible editable field.

The **Record** and **Finish recording** controls on Home also work without a shortcut. Starting from Home does not identify a field in another app. If delivery fails, open **View transcript** before recording again. History keeps a copy when saving is enabled.

## Where your words go

- **On this computer:** The downloaded model processes audio locally. Online fallback is off by default. If you enable it, Caelum can send audio to your provider when the model is missing or cannot load.
- **Online:** Your transcription provider receives audio and custom vocabulary. With refinement enabled, the configured cleanup provider also receives the transcript when a model call is needed. Clear **Online cleanup model** during setup or the cleanup **Model** in **Settings → Advanced** to use transcription alone.
- **History and clipboard:** Caelum saves final transcripts by default, not recordings. The local history database is unencrypted. Turn off **Save dictation history** in **Settings → Privacy & data** to stop saving new entries. Clipboard managers and exports can keep separate copies. See the [privacy and retention guide](privacy.md).


## Teach Caelum a spelling

Open **Dictionary** to add names and technical terms as vocabulary hints. Local Whisper and supported Parakeet models use these hints. Online dictation sends them to the speech provider. Other local engines can still use exact replacements after transcription.

To correct a recurring phrase, choose **Remember this correction** on Home after dictating, or open an entry in History. Select the words you heard, enter the spelling you want, preview the matches, then save. Replacements run on your computer. Older profiles keep their existing local-only rules until you enable **Use replacements for online dictation**.

## Find a previous dictation

Open **History** to search, copy or export saved text. Change retention or stop saving future dictations in **Settings → Privacy & data**. If a recording or insertion fails, see [troubleshooting](troubleshooting.md).
