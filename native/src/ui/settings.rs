use super::*;

impl Workspace {
    pub(super) fn tabs(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let small = self.compact_settings();
        let mut tabs = if small {
            hstack().flex_wrap()
        } else {
            vstack().w(px(160.))
        }
        .gap(px(4.))
        .flex_shrink_0();
        for tab in [
            Tab::General,
            Tab::Speech,
            Tab::Dictionary,
            Tab::Privacy,
            Tab::Appearance,
            Tab::Updates,
            Tab::Advanced,
        ] {
            let label = tab.label();
            let button = button(
                p,
                cx,
                format!("tab-{tab:?}"),
                label,
                if self.tab == tab {
                    Tone::Selected
                } else {
                    Tone::QuietOn(p.bg)
                },
                Cmd::Tab(tab),
            )
            .justify_start();
            tabs = if small {
                tabs.child(InlineButton::plain(button, label))
            } else {
                tabs.child(button)
            };
        }
        tabs.id("settings-groups")
            .role(Role::Navigation)
            .aria_label("Settings groups")
    }
    pub(super) fn settings(&self, cx: &Context<Self>) -> Div {
        match self.tab {
            Tab::General => self.general(cx),
            Tab::Speech => self.speech_settings(cx),
            Tab::Privacy => self.privacy(cx),
            Tab::Dictionary => self.dictionary(cx),
            Tab::Appearance => self.appearance(cx),
            Tab::Advanced => self.advanced(cx),
            Tab::Updates => self.updates(cx),
        }
    }
    fn general(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let a = &self.draft.app;
        let lang = self.value("language", cx);
        let status = self
            .shortcut_label
            .as_ref()
            .map(|s| format!("Active shortcut: {s}"))
            .or_else(|| self.shortcut.as_ref().err().cloned())
            .unwrap_or_default();
        vstack()
            .child(self.setting(
                "Recording shortcut",
                &status,
                self.shortcut_button(false, cx),
                false,
            ))
            .child(self.setting(
                "Recording mode",
                "",
                self.dropdown(
                    "mode",
                    "Recording mode",
                    &a.recording_mode,
                    &[("hold", "Hold to talk"), ("toggle", "Press to toggle")],
                    cx,
                ),
                false,
            ))
            .child(self.setting("Microphone", "", self.microphone_select(cx), false))
            .child(self.setting(
                "Test your microphone",
                "",
                InlineButton::icon(
                    p,
                    cx,
                    "test-mic",
                    "Test mic",
                    Tone::Neutral,
                    Icon::FlaskConical,
                    Cmd::OpenMic,
                ),
                false,
            ))
            .child(self.setting(
                "Language",
                "",
                self.dropdown(
                    "language",
                    "Language",
                    &lang,
                    &[
                        ("", "Auto"),
                        ("en", "English"),
                        ("hi", "Hindi"),
                        ("es", "Spanish"),
                        ("fr", "French"),
                        ("de", "German"),
                        ("ja", "Japanese"),
                    ],
                    cx,
                ),
                true,
            ))
    }
    fn speech_settings(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let s = &self.draft.stt;
        let selector = self.dropdown(
            "engine",
            "Transcription engine",
            &s.engine,
            &[("online", "Online"), ("local", "On this computer")],
            cx,
        );
        let view = vstack().child(self.setting(
            "Transcription engine",
            "Online sends speech and vocabulary to your provider. Optional cleanup sends the transcript to your cleanup provider. On this computer uses a downloaded model.",
            selector,
            false,
        ));
        if s.engine == "local" {
            let device = self
                .engine
                .local
                .loaded()
                .filter(|r| r.id == s.local_model)
                .map(|r| match r.device.to_ascii_lowercase().as_str() {
                    "cpu" => "Using CPU".to_owned(),
                    "cuda" => "Using NVIDIA CUDA".to_owned(),
                    "vulkan" => "Using Vulkan GPU".to_owned(),
                    _ => format!("Using {}", r.device),
                })
                .unwrap_or_else(|| {
                    if s.local_model.is_empty() {
                        String::new()
                    } else if self.library.installed.get(&s.local_model) == Some(&true) {
                        "The model will load when you next dictate.".into()
                    } else {
                        "Speech model not downloaded".into()
                    }
                });
            let devices = [("auto", "Auto"), ("gpu", "GPU"), ("cpu", "CPU")];
            let limits = [
                ("60", "1 minute"),
                ("300", "5 minutes"),
                ("900", "15 minutes"),
                ("0", "Never"),
            ];
            let fallback = [
                ("none", "Keep audio on this computer"),
                ("online", "Use Online"),
            ];
            let warning = "Use Online sends speech and vocabulary to your provider if the model fails to load. Unclear speech alone never triggers an upload.";
            let explanation = "Local dictation uses built-in rules for Dictionary replacements, clear English lists and spoken formatting commands. No text model is needed.";
            view.child(self.models(cx))
                .child(self.setting(
                    "Run local models on",
                    &device,
                    self.dropdown(
                        "device",
                        "Local model device",
                        &s.local_device,
                        &devices,
                        cx,
                    ),
                    false,
                ))
                .child(self.setting(
                    "Free memory after",
                    "The model loads again when you next dictate.",
                    self.dropdown(
                        "idle",
                        "Unload idle model",
                        &self.value("idle", cx),
                        &limits,
                        cx,
                    ),
                    false,
                ))
                .child(self.setting(
                    "If the model is missing or won’t load",
                    warning,
                    self.dropdown(
                        "fallback",
                        "Local model fallback",
                        &s.fallback,
                        &fallback,
                        cx,
                    ),
                    false,
                ))
                .child(note(explanation, p).py(px(16.)))
        } else {
            let provider = if self.value("stt-url", cx) == "https://api.groq.com/openai/v1" {
                "groq"
            } else {
                "custom"
            };
            let checking = self.busy.is_some();
            let check = InlineButton::icon(
                p,
                cx,
                "test-online",
                if checking {
                    "Checking…"
                } else {
                    "Test connection"
                },
                if checking {
                    Tone::DisabledOutline(p.bg)
                } else {
                    Tone::Neutral
                },
                Icon::Check,
                Cmd::Verify,
            );
            let keys = InlineButton::icon(
                p,
                cx,
                "manage-keys",
                "Manage keys",
                Tone::Secondary,
                Icon::KeyRound,
                Cmd::ManageKeys,
            );
            let providers = [("groq", "Groq"), ("custom", "Custom provider")];
            let fallback = [("none", "Ask me to retry"), ("local", "Use a local model")];
            let refinement = "A cleanup model can correct grammar, format lists and preserve code. Leave its model field empty to turn it off.";
            let settings = button(
                p,
                cx,
                "provider-settings",
                "Provider settings",
                Tone::NeutralOn(p.bg),
                Cmd::Tab(Tab::Advanced),
            );
            view.child(self.setting(
                "Transcribe with",
                "",
                self.dropdown(
                    "provider",
                    "Transcription provider",
                    provider,
                    &providers,
                    cx,
                ),
                false,
            ))
            .child(self.setting("Online refinement", refinement, settings, false))
            .child(self.setting(
                "Connection",
                "",
                hstack().gap(px(8.)).flex_wrap().child(check).child(keys),
                false,
            ))
            .child(self.setting(
                "When Online is unavailable",
                "",
                self.dropdown("fallback", "Online fallback", &s.fallback, &fallback, cx),
                false,
            ))
            .when(s.fallback == "local", |d| d.child(self.models(cx)))
            .child(self.setting(
                "Model",
                "",
                self.input("stt-model", "Transcription model").w(px(217.)),
                true,
            ))
        }
    }
    pub(super) fn privacy_text(&self) -> String {
        let processing = match (
            self.draft.stt.engine.as_str(),
            self.draft.stt.fallback.as_str(),
        ) {
            ("local", "online") => {
                "Online fallback is enabled. If the model can't run, that dictation and your custom vocabulary are sent to your online provider. If Online text cleanup is enabled, the text is sent to your cleanup provider."
            }
            ("local", _) => {
                "Audio stays on this computer. Caelum downloads speech models once from Hugging Face or GitHub."
            }
            _ => {
                "In Online mode, speech and custom vocabulary are sent to your transcription provider. Local mode transcribes on this computer and uses offline cleanup. In Online mode, when refinement is on, text is sent to your refinement provider."
            }
        };
        format!(
            "{processing} Regular dictations save final text in local history when Save dictation history is on (disable it in Settings → Privacy & data). Automatic paste may use the clipboard. After consent, practice records up to 15 seconds. The result is only shown in setup. History is not encrypted by Caelum. Exports and clipboard managers keep independent copies. Groq free usage has provider limits."
        )
    }
    fn privacy(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = &self.draft.desktop;
        let retention = if d.history_forever {
            "forever".to_owned()
        } else {
            self.value("retention", cx)
        };
        let choices = [
            ("7", "7 days"),
            ("30", "30 days"),
            ("90", "90 days"),
            ("forever", "Forever"),
        ];
        let paste = "Paste formatted dictation";
        let history = "Save dictation history";
        let detail = "Paste lists and tabbed text into supported apps. Terminal pastes use a single line. Automatic paste uses the clipboard. Clipboard managers may keep a copy.";
        vstack()
            .child(note("Text only, stored on this device", p).mb(px(16.)))
            .child(self.setting(
                paste,
                detail,
                toggle(p, cx, paste, d.paste_formatted, Cmd::Toggle("paste")),
                false,
            ))
            .child(self.setting(
                history,
                "",
                toggle(p, cx, history, d.history_enabled, Cmd::Toggle("history")),
                false,
            ))
            .child(self.setting(
                "Keep history for",
                "",
                self.dropdown("retention", "Keep history for", &retention, &choices, cx),
                false,
            ))
            .child(self.setting("Saved dictations", "", self.history_tools(cx), false))
            .child(
                vstack()
                    .py(px(16.))
                    .gap(px(16.))
                    .child(self.disclosure("privacy", "How your data is handled", cx))
                    .when(self.expanded == Some("privacy"), |d| {
                        d.child(text(self.privacy_text(), 14., p.ink))
                    }),
            )
    }
    pub(super) fn disclosure(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        let open = self.expanded == Some(id);
        hstack()
            .focus_target()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .tab_index(0)
            .rounded(px(4.))
            .link_focus(p)
            .min_h(px(32.))
            .gap(px(6.))
            .cursor_pointer()
            .on_click(cx.listener(move |v, _, w, cx| v.dispatch(Cmd::Expand(id), w, cx)))
            .child(text(if open { "▼" } else { "▶" }, 11., p.ink))
            .child(text(label, 14., p.ink))
    }
    fn appearance(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        vstack()
            .child(self.setting(
                "Appearance",
                "",
                self.dropdown(
                    "appearance",
                    "Appearance",
                    &self.draft.desktop.theme,
                    &[
                        ("dark", "Dark"),
                        ("light", "Light"),
                        ("system", "Follow system"),
                    ],
                    cx,
                ),
                false,
            ))
            .child(self.setting(
                "High contrast",
                "",
                toggle(
                    p,
                    cx,
                    "High contrast",
                    self.draft.app.high_contrast,
                    Cmd::Toggle("contrast"),
                ),
                !self.native_shortcut(),
            ))
            .when(self.native_shortcut(), |d| {
                d.child(self.setting(
                    "Recording pill",
                    if cfg!(windows) {
                        "Keep the meter on screen. Drag it to move it."
                    } else {
                        "Keep the meter on screen."
                    },
                    toggle(
                        p,
                        cx,
                        "Recording pill",
                        self.pill_enabled,
                        Cmd::Toggle("pill"),
                    ),
                    true,
                ))
            })
    }
    pub(super) fn labeled(&self, id: &'static str, label: &'static str) -> Div {
        vstack()
            .gap(px(8.))
            .child(
                text(label, 14., self.p.ink)
                    .h(px(14.))
                    .flex_shrink_0()
                    .line_height(px(14.))
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(self.input(id, label))
    }
    fn advanced(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let small = self.compact_settings();
        let mut body = vstack();
        for (cleanup, name, url, model, key) in [
            (
                false,
                "Online transcription",
                "stt-url",
                "stt-model",
                "stt-name",
            ),
            (
                true,
                "Online text cleanup",
                "cleanup-url",
                "cleanup-model",
                "cleanup-name",
            ),
        ] {
            let row = || {
                if small {
                    vstack().gap(px(16.))
                } else {
                    hstack().items_start().gap(px(16.))
                }
            };
            let field = |name, label| self.labeled(name, label).when(!small, |d| d.flex_1());
            let section = vstack()
                .py(px(24.))
                .gap(px(16.))
                .child(title(name, p))
                .child(
                    row()
                        .child(field(url, "Provider URL"))
                        .child(field(model, "Model")),
                )
                .child(
                    row()
                        .child(field(key, "API key name"))
                        .when(!small || cleanup, |d| {
                            d.child(vstack().when(!small, |d| d.flex_1()).when(cleanup, |d| {
                                d.gap(px(8.))
                                    .child(
                                        text("Reasoning effort", 14., p.ink)
                                            .line_height(px(14.))
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(self.dropdown(
                                        "reasoning",
                                        "Reasoning effort",
                                        &self.draft.cleanup.reasoning_effort,
                                        &[
                                            ("", "Default"),
                                            ("low", "Low"),
                                            ("medium", "Medium"),
                                            ("high", "High"),
                                        ],
                                        cx,
                                    ))
                            }))
                        }),
                );
            body = body.child(section);
        }
        if online::needs_consent(&self.draft.cleanup) {
            body = body
                .child(text(
                    "This contributor model may retain and use your text for training.",
                    14.,
                    p.danger,
                ))
                .child(button(
                    p,
                    cx,
                    "allow-contributor",
                    "Allow contributor refinement",
                    Tone::NeutralOn(p.bg),
                    Cmd::Consent,
                ));
        }
        body
    }
    fn updates(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = &self.draft.desktop;
        let stopped = self.phase == Phase::Stopped;
        let action = if stopped {
            Cmd::Control(CaptureAction::StartService)
        } else {
            Cmd::Ask(
                "Stop the dictation service?",
                "Active or retryable audio will be discarded. Start the service again to record.",
                Box::new(Cmd::Control(CaptureAction::StopService)),
            )
        };
        let mut page = vstack()
            .child(self.setting(
                "Start at login",
                "",
                toggle(p, cx, "Start at login", self.autostart, Cmd::Startup),
                false,
            ))
            .child(self.setting(
                "Add to app launcher",
                "",
                button(
                    p,
                    cx,
                    "launcher",
                    "Add to launcher",
                    Tone::NeutralOn(p.bg),
                    Cmd::Launcher,
                ),
                false,
            ))
            .child(self.setting(
                "Dictation service",
                "",
                button(
                    p,
                    cx,
                    "stop-service",
                    if stopped {
                        "Start service"
                    } else {
                        "Stop service"
                    },
                    Tone::NeutralOn(p.bg),
                    action,
                ),
                false,
            ))
            .child(self.setting(
                "Update channel",
                "Nightly includes published release candidates.",
                self.dropdown(
                    "channel",
                    "Update channel",
                    &d.update_channel,
                    &[("stable", "Stable"), ("nightly", "Nightly")],
                    cx,
                ),
                false,
            ));
        page = self.release_row(page, cx).child(self.setting(
            "Check updates when Caelum opens",
            "",
            toggle(
                p,
                cx,
                "Check updates on launch",
                d.check_updates,
                Cmd::Toggle("updates"),
            ),
            false,
        ));
        page
    }
}
