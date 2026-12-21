# Install on Windows

Use the Windows x64 installer. For on-device transcription, your processor also needs AVX2 support and enough available memory for the model.

## Download and verify

1. Select **Download Caelum** on the [Caelum homepage](/) to start the download. If a package list opens, select **Windows x64** and download the installer.
2. Open **All packages and checksums** in the homepage footer to see the signed SHA-256 value.
3. Open PowerShell in your downloads folder. Check that the filename below matches your installer.

~~~powershell
Get-FileHash -Algorithm SHA256 .\{{installer}}
~~~

Compare the full hash with the value under **Windows x64**. Uppercase and lowercase letters are equivalent. If the values differ, discard the file and download it again.

## Start dictating

Run the verified installer and open Caelum. Allow microphone access for desktop apps in Windows privacy settings, then select your input in Caelum.

Open Notepad and click in a blank document. Hold **Ctrl + Win**, say a sentence, then release both keys. If you chose a different shortcut during setup, use that instead.

## If nothing appears

Check **Home** for your transcript. Run the microphone test and try a different shortcut if another app uses the same keys. See [Troubleshooting](troubleshooting.md) for more help.
