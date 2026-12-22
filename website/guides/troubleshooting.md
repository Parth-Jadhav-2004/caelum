# Troubleshooting

Start with a short sentence in an empty text editor. This helps separate microphone and shortcut problems from issues with a particular app.

## The microphone meter is still

In **Settings > {{microphoneTab}}**, select the device that responds in your operating system's input meter. Check the mute switch and microphone permissions. Reconnect USB or Bluetooth devices before running the test again.

## The shortcut does nothing

Try **Record** on Home. If that works, check your shortcut binding and restart Caelum after changing it. On Linux, approve the desktop shortcut request. See the [Linux guide](linux.md) or [Windows guide](windows.md) for default shortcuts.

## My words did not appear

Check Home for the transcript before you start another recording. Click in the destination field and keep it focused until dictation finishes.

## An offline model will not load

Check the model's download status in the offline model list. Confirm that your processor supports AVX2 and that you have enough disk space and free memory. Try a smaller model if memory is limited.

## Online transcription fails

Check your connection, provider key, endpoint and selected model. If the problem persists, [report an issue](https://github.com/Parth-Jadhav-2004/caelum/issues/new/choose) with your operating system, Caelum version and steps to reproduce it. Leave out keys, recordings and private transcripts.
