# Dictate your first sentence

1. Open Caelum and choose **Local** or **Cloud**. For local dictation, pick a model for your language and download it. Local inference on x86-64 needs AVX2 and enough free memory for the model. For online dictation, enter your provider key. After setup, switch engines on **Home** and update keys in **Models → Manage keys**.
2. Select your microphone and run the local mic test. Set your shortcut and try **Practice**. Online practice asks before uploading audio.
3. Click in your editor or browser input. Hold the configured shortcut, dictate, then release it. If you switch away, return to the same field within 60 seconds after transcription finishes. Caelum inserts at the current caret once it verifies the field. Escape cancels the wait. In toggle mode, press the shortcut again to finish.

Click the shortcut keys on Home and press a new combination, such as Ctrl + Shift + D. Press Escape to cancel. You can also change it in Settings. On supported desktops, drag the pill during recording to move it. It disappears when recording ends.

Caelum formats clear spoken lists automatically and inserts directly into supported fields without using the clipboard. Multiline editors can preserve line breaks. If delivery fails, open **View transcript** on Home.

The **Record** and **Finish recording** controls on Home also work without a shortcut. Starting from Home does not identify a field in another app. If delivery fails, open **View transcript** before recording again. History keeps a copy when saving is enabled.

## Where your words go

- **On this computer:** The downloaded model processes audio locally. Online fallback is off by default. If you enable it, Caelum can send audio to your provider when the model is missing or cannot load.
- **Online:** Your transcription provider receives audio and custom vocabulary. With refinement enabled, the configured cleanup provider also receives the transcript when a model call is needed. Clear **Online cleanup model** during setup or the cleanup **Model** in **Settings → Advanced** to use transcription alone.
- **History and exports:** Caelum saves final transcripts by default, not recordings. The local history database is unencrypted. Turn off **Save dictation history** in **Settings → Application** to stop saving new entries. Exports can keep separate copies. See the [privacy and retention guide](privacy.md).


## Teach Caelum a spelling

Open **Vocabulary** to add names and technical terms as vocabulary hints. Local Whisper and supported Parakeet models use these hints. Online dictation sends them to the speech provider. Other local engines can still use exact replacements after transcription.

To correct a recurring phrase, open the entry in History and choose **Remember this correction**. Select the words you heard, enter the spelling you want, preview the matches, then save. Replacements run on your computer. Older profiles keep their existing local-only rules until you enable **Use replacements for online dictation**.

## Find a previous dictation

Open **History** to search or export saved text. Choose **Copy transcript** on a row to copy the full text to the clipboard. Change retention or stop saving future dictations in **Settings → Application**. If a recording or insertion fails, see [troubleshooting](troubleshooting.md).
