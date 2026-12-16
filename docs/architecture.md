# Application architecture

[Startup](../native/src/main.rs) opens the profile and routes commands to the CLI or [GPUI workspace](../native/src/ui/mod.rs). The workspace owns the settings draft, navigation and recording indicator. [Platform adapters](../native/src/platform/mod.rs) handle global shortcuts, the tray, target validation and delivery.

[Session](../native/src/session.rs) handles capture, cancellation and retry. [Speech](../native/src/speech.rs) routes local and online recognition off the UI thread. Only final text reaches [history](../native/src/history.rs). Export applies the current retention policy before writing a new JSONL file.

Linux launchers share one executable in `/opt/caelum/bin`. Windows installs Caelum Native alongside older releases. Both use the existing profile formats. The Python reference engine supports [paired replay and upgrade checks](gpui-port.md) and runs separately from the desktop.
