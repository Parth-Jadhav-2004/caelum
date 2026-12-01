# Dictate your first sentence

1. Open Caelum and choose **On this computer** or **Online**. For local dictation, pick a model for your language and download it. Local inference on x86-64 needs AVX2 and enough free memory for the model. For online dictation, enter your provider key.
2. Select your microphone and run the local mic test. Set your shortcut and try **Practice**. Online practice asks before uploading audio.
3. On **Home**, select **Record**, say “Meet me at the station at nine,” then select **Finish recording**. If Caelum shows **Copied**, paste into your editor. Otherwise, select **Copy transcript** on Home or copy the saved entry from History.

For hold-to-talk, focus a text field, hold your shortcut while speaking, then release. Automatic clipboard copying is off by default. Native Hyprland inserts directly into the focused app without changing your clipboard (using desktop accessibility when exposed, or Wayland virtual keyboard input otherwise); portable Linux desktops use desktop accessibility when supported, and Windows inserts into native edit controls and types single-line dictation into focused browser fields and terminal prompts. If the field is unsupported or focus changes, use **Copy transcript** on Home. The Home controls also work if the desktop denies the shortcut.

## Where your words go

- **On this computer:** The downloaded model processes audio locally. Online fallback is off by default. If you enable it, Caelum can send audio to your provider when the model is missing or cannot load.
- **Online:** Your transcription provider receives audio and custom vocabulary. With refinement enabled, the configured cleanup provider also receives the transcript when a model call is needed. Clear **Online cleanup model** during setup or the cleanup **Model** in **Settings → Advanced** to use transcription alone.
- **History and clipboard:** Caelum saves final transcripts by default, not recordings. The local history database is unencrypted. Turn off **Save dictation history** in **Settings → Privacy & data** to stop saving new entries. Clipboard managers and exports can keep separate copies. See the [privacy and retention guide](privacy.md).


## Teach Caelum a spelling

Open **Dictionary** to add names and technical terms as vocabulary hints. Local Whisper and supported Parakeet models use these hints. Online dictation sends them to the speech provider. Other local engines can still use exact replacements after transcription.

To correct a recurring phrase, choose **Remember this correction** on Home after dictating, or open an entry in History. Select the words you heard, enter the spelling you want, preview the matches, then save. Replacements run on your computer. Older profiles keep their existing local-only rules until you enable **Use replacements for online dictation**.

## Find a previous dictation

Open **History** to search, copy or export saved text. Change retention or stop saving future dictations in **Settings → Privacy & data**. If a recording or insertion fails, see [troubleshooting](troubleshooting.md).
