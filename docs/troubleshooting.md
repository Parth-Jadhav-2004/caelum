# Troubleshooting dictation

| Symptom | What to try |
| --- | --- |
| The mic test is silent | In **Settings → Advanced**, select the input that moves the OS input meter. Check mute and microphone permissions. Reconnect the device and run the local mic test again. |
| Holding the shortcut does nothing | Try **Record** and **Finish recording** on Home. On a portal desktop, grant the shortcut request. Restart the service after changing its binding. |
| The words appear on Home but not in the field | Start with the shortcut in the destination field and return to that same field within 60 seconds after transcription finishes. Reopening an editor can create a different field. On Linux, use an editor with AT-SPI editable text support and clear any selection. Open **View transcript** on Home to recover an undelivered result. |
| Local transcription is unavailable | In **Models**, check the model’s download status, free memory and CPU support. On x86-64 the local engine requires AVX2. |
| Online transcription fails | Check network access, selected model, endpoint and saved key in **Models → Manage keys**. If refinement fails after transcription, Caelum can still deliver the dictated text. |
| An update appears to have stalled | Open **Settings → System**. On Windows, reopen Caelum and retry **Update & restart** if setup was interrupted. On Linux, check for a desktop authorization prompt. |

For compositor, insertion or blank-window issues, see [Linux first-run help](linux.md#first-run-help). For WebView2, installation and Windows input behavior, see the [Windows guide](windows.md). When [reporting an issue](https://github.com/Parth-Jadhav-2004/caelum/issues/new/choose), include the release, OS and a non-sensitive example.
