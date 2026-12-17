# Install on Windows

Use the Windows x64 installer. For on-device transcription, your processor also needs AVX2 support and enough available memory for the model.

## Download and verify

1. Select **Download Caelum** on the [Caelum homepage](/caelum/) and choose **Windows x64**.
2. Download the installer and keep the signed SHA-256 value visible.
3. Open PowerShell in your downloads folder. Replace the example filename with the name of your installer.

~~~powershell
Get-FileHash -Algorithm SHA256 .\caelum-0.5.5-x64-setup.exe
~~~

Compare the full hash with the value in the download dialog. Uppercase and lowercase letters are equivalent. If the values differ, discard the file and download it again.

## Start dictating

Run the verified installer and open Caelum. Allow microphone access for desktop apps in Windows privacy settings, then select your input in Caelum.

Open Notepad and click in a blank document. Hold **Ctrl + Win**, say a sentence, then release both keys. If you chose a different shortcut during setup, use that instead.

## If nothing appears

Check **Home** for your transcript. Run the microphone test and try a different shortcut if another app uses the same keys. See [Troubleshooting](troubleshooting.md) for more help.
