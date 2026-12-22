# Privacy and resource policy

Microphone capture occurs during an accepted dictation, an explicitly requested three-second local microphone test, or the explicitly consented up-to-15-second setup practice recording. The test does not upload, play back, or save audio. Dictation audio is retained in bounded process memory for finalization and explicit retry, then references/buffers are discarded. Audio is never written to a history file. This is ordinary process-memory disposal, not a guarantee of secure erasure against swap, core dumps, or privileged inspection.

## Optional desktop history

History is enabled by default. Turn off **Save dictation history** in Settings → Application, or set `desktop.history_enabled = false`, to prevent new transcript/database writes. Existing entries remain available for deletion and export; turning saving off does not delete them. When enabled, completed final text is saved in an owner-only SQLite file beneath the user's data directory. The database records completion time, recording duration, whitespace-delimited word count, dispatch latency, model identifiers, refinement and insertion status, and a user-configured STT rate estimate. It stores the final text you see in History. It omits intermediate recognition results, recordings, source-app identity, API keys and prompts. Failed/cancelled/no-speech sessions are not saved. A history-write failure does not retry insertion; the dashboard reports a storage warning.

When history is enabled, completed dictations are saved automatically and remain visible until explicitly deleted or expired. Retention is applied whenever history is read or written. Caelum does not run a cleanup timer while closed. Deleting an entry or all entries recalculates statistics derived from retained history. A separate aggregate word total starts from saved history at migration and accumulates future saved dictations. It survives entry deletion and expiry without retaining deleted text, timestamps, or per-entry identifiers. With history saving off, new dictations do not update this total. Removing the history database also removes the aggregate. SQLite secure deletion and compaction reduce recoverable content within the live database but do **not** promise erasure from SSDs, filesystem snapshots, journals, backups, or prior exports. The database is not encrypted by Caelum: use OS disk encryption for at-rest protection. Same-user processes and privileged users remain within the trust boundary.

Export is an explicit action with a sensitivity warning. Exported JSONL contains retained final transcripts and metadata in plain text, uses owner-only permissions, and refuses to overwrite an existing file. Exported files are independent of later history deletion. The desktop window deliberately displays saved final transcripts, so consider screen sharing and unlocked desktops.

On this computer, a downloaded model transcribes speech locally without credentials. Provisioning downloads model files; local practice never uploads. Normal local dictation only tries an online provider if you explicitly enable online fallback. Online transcription sends captured speech and custom vocabulary (the request prompt) to your configured provider, Groq by default. When you select OpenRouter, it routes requests to an underlying model provider. Changing providers in the picker disables text cleanup until you configure it again. Online cleanup is enabled on fresh profiles and its configured provider receives the canonical transcript and conservative system prompt when refinement needs a model call. Clear the cleanup model to disable this transfer. Background chunking uploads before release when explicitly enabled. Linux saves credentials using Secret Service when available. Its fallback is an unencrypted, owner-only file under the Caelum config directory. Windows uses Credential Manager, with a file fallback protected for the current Windows user by DPAPI. Legacy plaintext Windows records are migrated on access. If migration fails, Caelum reports the failure and the old file still needs protection. Saved keys override legacy environment keys. Deletion clears managed storage and prevents legacy environment values from returning, but does not edit external shell/environment files. A custom `--config` file uses a private credential and setup namespace tied to its absolute path instead of inheriting normal-profile authorization. Keys saved there are usable only with the normalized provider origins validated when they were entered. Keys are never part of HUD IPC. OpenAI cleanup requests explicitly use `store=false`; provider retention and abuse-monitoring policies remain independent of local history. Review [OpenAI data controls](https://developers.openai.com/api/docs/guides/your-data) and your Groq account policies.

**Remember this correction** in History details uses the selected History entry. The editor previews matches locally and saves the confirmed phrase and spelling to settings. Speech and refinement requests exclude saved replacement rules. Vocabulary entries are separate and can be sent to the speech provider.

The native desktop app never reads or replaces your clipboard for dictation. Choosing **Copy transcript** in History writes the full saved text to the system clipboard. Clipboard managers may retain it independently. Windows uses native edit controls or Unicode input. Linux uses AT-SPI editable text. Caelum verifies the original field before insertion. If focus moves, it holds the finished text for up to 60 seconds while waiting for that field to regain focus. Escape and session lock cancel pending insertion. If delivery fails, open **View transcript** on Home before the next recording or cancellation. The legacy history field `copied` records unsuccessful delivery. It does not indicate a clipboard write.

Clear spoken lists are formatted automatically. Supported multiline editors receive the layout directly. Recognized Windows terminals receive one line without a submit key.

The HUD receives session identifiers, status enums, elapsed milliseconds, normalized energy history, output name, and fixed error codes. It never receives audio, transcript text, prompts, or credentials. IPC/control sockets are restricted to the current UID and a mode-700 runtime directory. Another process running as the same user is within the trust boundary.

Diagnostics contain numeric metrics and fixed status fields only, retained for at most 100 sessions in RAM. Benchmark reports write numeric results only when explicitly requested by the benchmark CLI; the source corpus/reference files are supplied and managed by the user. Normal logs do not contain provider response bodies or transcripts.

Contributor model or endpoint names require explicit training consent in setup, saved for the exact refinement endpoint and model. Editing either invalidates that consent. Without matching consent, refinement sends no text and returns raw transcription. Custom aliases that hide a provider’s training tier cannot be detected: review custom provider policies before enabling them. When cleanup uses Meta Muse Spark Contributor, submitted prompts/transcripts and responses may be used to train future Meta models under [Contributor mode](https://dev.meta.ai/docs/pricing-rate-limits). Local history settings and `store=false` do not override this provider policy.


Background chunking admits uploads only after the recording meets the local
no-speech threshold. It retains the original audio boundaries to preserve quiet
openings. Once uploads begin, cancellation cannot recall audio already received
by a provider.

## First-launch setup

Setup explains this data flow before practice uploads. Local microphone testing
never uploads. Provider validation sends only credentials to model-list endpoints;
it does not send audio or transcripts. After you choose Record practice, practice records
up to 15 seconds and saves no history entry or audio file. Online practice requires explicit upload consent; local practice uses the downloaded model without that consent. The result appears only in setup. Closing setup cancels pending work and
ignores late results; an upload already received by a provider cannot be recalled.
Setup progress contains only a stage number and completion flag, never keys or
practice text. Reopening Online setup can revalidate provider access; local practice does not need credentials.

## Update checks

Official updater-enabled native packages contact GitHub when the desktop window
opens to fetch signed release metadata for the saved channel. Nightly also requests public release listings from the GitHub API. GitHub and its download CDN can observe
your IP address and requested release/asset paths. Update requests do not include
provider credentials, recordings, transcripts, history, device identifiers, or
analytics events. Disable automatic checking in Settings → System to
prevent launch-time checks; manual checks remain available. Package downloads
require approval and are stored in the user's private data directory until
installation or discard. Switching to Stable removes a verified pending RC. Linux installation requests administrator privileges through the desktop’s polkit agent. Windows opens the verified installer. The background service never performs update
network requests. See [updater security and lifecycle](updates.md).

## Website and download statistics

The product site is hosted on Vercel. Maintainers read GitHub’s aggregate installer download counts by release. A repeat download can add another count. This measurement requires no analytics code in the desktop app.
