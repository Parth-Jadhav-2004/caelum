# Caelum design

Caelum opens on Home, where the recording shortcut and the current dictation take priority. The [Rust desktop](native/src/ui/mod.rs) uses GPUI on Windows and Linux. The [Next.js website](website/README.md) introduces the app, distributes verified builds and publishes the guides.

## First run

[Setup](native/src/ui/setup.rs) opens in a 660 × 500 window without the sidebar or step labels. Check the microphone first. Offer Cloud and Local, then show the connection check or model download for the chosen engine. Explain what leaves the device beside the Cloud choice. Keep contributor training a separate opt-in. A saved key alone does not establish a working connection.

Practice shows the shortcut as editable keycaps. Resume verified steps when possible. Finishing or skipping setup opens the regular desktop window, normally 960 × 720 logical pixels within the available work area.

## Navigation and layout

The [sidebar](native/src/ui/shell.rs) lists Home, History, Vocabulary, Insights and Models. Settings sits at the bottom and opens over the current page. Keep the full version on one line beside the update control.

- At window widths of 768 px and above, the 184 px sidebar stays visible. In narrower windows, Ctrl+B opens the navigation drawer. Ctrl+K opens the command palette.
- Limit the content column to 1,024 px, or 1,440 px for Models. Use 32 px horizontal padding, reduced to 16 px in compact layouts.
- Keep the page and its scroll position intact behind Settings. Dim the background and use a subtle blur where supported. Give the dialog equal margins on all sides. When the available pane is narrower than 640 px, let the tab controls wrap.

## Dictation and recovery

[Home](native/src/ui/home.rs) shows the engine switch, recording controls, words today, words per minute, day streak and latest dictations. Show each shortcut key separately. In hold mode, release to finish. In toggle mode, press again. Keep the current status and any recovery action together.

The [recording pill](native/src/ui/pill.rs) appears on Windows, Hyprland and X11 when enabled. Start with a visible cue, then draw neutral level bars with the newest sample on the right. Allow repositioning without taking focus from the editor. Hide the pill when work ends. Other Wayland sessions use notifications.

Dictation goes to the original field. If focus moves, wait up to 60 seconds for the user to return. Escape or locking the session cancels the wait. Keep undelivered text on Home. Never dispatch the same insertion twice. Automatic delivery and retries leave the clipboard alone. Suggest **Copy transcript** only when the saved History row exists.

## Library and preferences

| Surface | What the user can do |
| --- | --- |
| [History](native/src/ui/home.rs) | Search saved transcripts, open details from the row or chevron, and start **Remember this correction** from details. Keep row actions visible. Warn that exported text is unencrypted and survives deletion. |
| [Vocabulary](native/src/ui/dictionary.rs) | Add vocabulary hints and exact replacements. Explain that Local always applies replacements and Cloud follows its switch. |
| [Insights](native/src/ui/insights.rs) | Review the last seven days and explore the daily calendar by keyboard. Show the selected date and word count above the grid. Distinguish selection from keyboard focus. |
| [Models](native/src/ui/model_picker.rs) | Configure Cloud providers and manage Local downloads. Distinguish the active engine from remembered choices. Show download sizes and preview details on hover or focus without changing selection. Show Speed and Accuracy out of 10 only for [comparable measurements](docs/model-benchmarks.md). |
| [Settings](native/src/ui/settings.rs) | Choose Appearance, Shortcuts, Application, System, Advanced or About. Put microphone and language preferences in Advanced, updates in System and offline license information in About. |

## Visual language

Use Inter for interface text, 20 px page headings, 14 px body text and medium-weight section headings. Keep help beside the relevant control. Standard panels use a 10 px radius, 24 px padding and 16 px gaps. Use the [desktop palette](native/src/ui/style.rs) for surfaces and focus indicators.

| Role | Light | Dark |
| --- | --- | --- |
| Canvas | #fbfbfa | #121214 |
| Sidebar | #f4f4f3 | #0e0e10 |
| Panel | #f4f4f3 | #18181b |
| Popover | #ffffff | #1c1c20 |
| Hover | #eaeae8 | #1f1f23 |
| Border | #e7e7e5 | #26262b |
| Text | #222226 | #ededef |
| Secondary text | #494952 | #babac4 |
| Focus ring | #175cc2 | #98caff |

Appearance offers Auto, Light and Dark. Auto follows the system. High contrast strengthens the canvas, text and borders. Preserve the individual colours of the sidebar icons. Reserve red for errors and use text to explain what happened.

Use real heading and dialog roles, accessible names for icon buttons, a skip action and visible keyboard focus. Draw focus outside fields without changing their borders. Keep selected, hovered and focused states distinct. Give keyboard users access to the same previews as pointer users. Keep essential instructions and errors visible without hovering.

## Website

Keep downloads on the homepage. Offer a direct package only for an unambiguous supported target. Otherwise let the visitor choose inline and retain that choice when platform hints arrive. Keep checksums accessible and explain the Windows SmartScreen warning before download. Use the verified stable version consistently across the homepage and generated documentation.

Check changes against the [desktop acceptance guide](docs/acceptance.md), [native build instructions](docs/desktop-reference.md) and [website checks](website/README.md). Use an isolated profile for desktop testing.
