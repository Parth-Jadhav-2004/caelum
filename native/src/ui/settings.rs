use super::*;

// The configured endpoint owns its model IDs. Never offer Groq presets for a custom endpoint.
fn online_choices(groq: bool, configured: &str) -> Vec<&str> {
    let mut choices = if groq {
        vec!["whisper-large-v3-turbo", "whisper-large-v3"]
    } else {
        Vec::new()
    };
    if !choices.contains(&configured) {
        choices.push(configured);
    }
    choices
}

fn online_description(
    provider: &str,
    online: bool,
    configured: bool,
    key: credentials::Storage,
) -> String {
    let mut description = provider.to_owned();
    if configured {
        description.push_str(if online {
            " · Active"
        } else {
            " · Saved for Online"
        });
    }
    if matches!(
        key,
        credentials::Storage::Missing | credentials::Storage::Unavailable
    ) {
        description.push_str(" · Add a key in Manage keys");
    }
    description
}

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
    pub(super) fn models_page(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let s = &self.draft.stt;
        let online = s.engine == "online";
        let groq = self.value("stt-url", cx) == "https://api.groq.com/openai/v1";
        let provider = if groq { "Groq" } else { "Custom provider" };
        let configured = self.value("stt-model", cx);
        let mut cards = vstack()
            .id("engine-cards")
            .role(Role::RadioGroup)
            .aria_label("Online models")
            .gap(px(12.));
        let (split, columns) = self.model_layout();
        let choices = online_choices(groq, &configured);
        let columns = columns.min(choices.len());
        for (row_index, chunk) in choices.chunks(columns).enumerate() {
            let mut row = hstack().gap(px(12.)).items_stretch();
            for (i, &id) in chunk.iter().enumerate() {
                let index = row_index * columns + i;
                let selected = online && id == configured;
                let name = match id {
                    "whisper-large-v3-turbo" if groq => "Whisper Large v3 Turbo",
                    "whisper-large-v3" if groq => "Whisper Large v3",
                    "" => "Choose a model",
                    _ => id,
                };
                let description =
                    online_description(provider, online, id == configured, self.key_status[0]);
                let command = Cmd::Choose("online-model", id.to_owned());
                let radio = hstack()
                    .justify_center()
                    .size(px(16.))
                    .flex_shrink_0()
                    .rounded_full()
                    .border_1()
                    .border_color(if selected { p.primary } else { p.input })
                    .when(selected, |d| {
                        d.child(div().size(px(10.)).rounded_full().bg(p.primary))
                    });
                row = row.child(
                    hstack()
                        .items_start()
                        .flex_1()
                        .min_w_0()
                        .min_h(px(132.))
                        .focus_target()
                        .id(SharedString::from(format!("engine-card-{index}")))
                        .tab_index(0)
                        .role(Role::RadioButton)
                        .aria_label(format!("{name} {description}"))
                        .aria_toggled(if selected {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                        .gap(px(8.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if selected { p.ink } else { p.border })
                        .when(selected, |d| d.bg(p.panel))
                        .cursor_pointer()
                        .hover(move |d| d.bg(p.hover))
                        .keyboard_focus(p.keyboard_cues, move |d| d.border_color(p.ring).border_2())
                        .child(radio)
                        .child(
                            vstack()
                                .flex_1()
                                .gap(px(4.))
                                .child(
                                    text(name.to_owned(), 14., p.ink)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(note(description, p)),
                        )
                        .on_click(
                            cx.listener(move |v, _, w, cx| v.dispatch(command.clone(), w, cx)),
                        ),
                );
            }
            for _ in chunk.len()..columns {
                row = row.child(space());
            }
            cards = cards.child(row);
        }
        let left = vstack()
            .min_w_0()
            .when(split, |d| d.flex_1())
            .gap(px(16.))
            .child(title("Online models", p))
            .child(cards)
            .child(note(
                "Online requires an API key and sends speech and custom vocabulary to your provider.",
                p,
            ));
        let right = vstack()
            .min_w_0()
            .when(split, |d| d.flex_1())
            .gap(px(16.))
            .child(title("Offline models", p))
            .child(note("Download once. Files stay on this computer. No provider key is needed for offline speech. Leave online fallback off to keep audio local.", p))
            .child(self.models(cx));
        let groups = if split {
            hstack().items_start()
        } else {
            vstack()
        };
        let view = vstack()
            .gap(px(24.))
            .child(groups.gap(px(24.)).child(left).child(right));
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
            view.child(self.setting(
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
            let provider = if groq { "groq" } else { "custom" };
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
            let settings = button(
                p,
                cx,
                "provider-settings",
                "Provider settings",
                Tone::NeutralOn(p.bg),
                Cmd::Tab(Tab::Advanced),
            );
            view.when(
                matches!(
                    self.key_status[0],
                    credentials::Storage::Missing | credentials::Storage::Unavailable
                ),
                |d| {
                    d.child(
                        note(
                            "Open Manage keys to add or restore your transcription key.",
                            p,
                        )
                        .mt(px(8.)),
                    )
                },
            )
            .child(self.setting(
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
            .child(self.setting("Online refinement", "", settings, false))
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
            .child(self.provider_fields(false, cx))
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
            "{processing} Regular dictations save final text in local history when Save dictation history is on (disable it in Settings → Privacy & data). Dictation goes directly to supported fields without using the clipboard. After consent, practice records up to 15 seconds. The result is only shown in setup. History is not encrypted by Caelum. Exports remain separate. Groq free usage has provider limits."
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
        let history = "Save dictation history";
        vstack()
            .child(note("Text only, stored on this device", p).mb(px(16.)))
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
            .child(self.setting("Saved dictations", "", self.history_tools(cx), true))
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
                !self.supports_pill(),
            ))
            .when(self.supports_pill(), |d| {
                d.child(self.setting(
                    "Recording pill",
                    "Show the meter while recording. Drag it to move it.",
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
        let mut body = self.provider_fields(true, cx);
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
    fn provider_fields(&self, cleanup: bool, cx: &Context<Self>) -> Div {
        let p = self.p;
        let small = self.compact_settings();
        let (name, url, model, key) = if cleanup {
            (
                "Online text cleanup",
                "cleanup-url",
                "cleanup-model",
                "cleanup-name",
            )
        } else {
            ("Online transcription", "stt-url", "stt-model", "stt-name")
        };
        let row = || {
            if small {
                vstack().gap(px(16.))
            } else {
                hstack().items_start().gap(px(16.))
            }
        };
        let field = |name, label| self.labeled(name, label).when(!small, |d| d.flex_1());
        vstack()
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
            )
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
        let expanded = self.expanded == Some("licences");
        page.child(
            button(
                p,
                cx,
                "model-licences",
                "Model licences",
                Tone::Quiet,
                Cmd::Expand("licences"),
            )
            .aria_expanded(expanded),
        )
        .when(expanded, |d| {
            d.children(
                models::catalog()
                    .iter()
                    .filter(|m| !m.retired() || self.library.installed.get(&m.id) == Some(&true))
                    .map(|m| {
                        note(
                            format!(
                                "{} - {} ({})",
                                m.label, m.licence.attribution, m.licence.url
                            ),
                            p,
                        )
                        .py(px(6.))
                    }),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{online_choices, online_description};
    use crate::credentials::Storage;

    #[test]
    fn key_warning_preserves_online_model_status() {
        for key in [Storage::Missing, Storage::Unavailable] {
            assert_eq!(
                online_description("Groq", false, true, key),
                "Groq · Saved for Online · Add a key in Manage keys"
            );
            assert_eq!(
                online_description("Groq", true, true, key),
                "Groq · Active · Add a key in Manage keys"
            );
            assert_eq!(
                online_description("Groq", false, false, key),
                "Groq · Add a key in Manage keys"
            );
        }
        assert_eq!(
            online_description("Groq", false, true, Storage::Keyring),
            "Groq · Saved for Online"
        );
    }

    #[test]
    fn online_cards_preserve_custom_models_and_do_not_duplicate_the_default() {
        let default = crate::config::Config::default().stt.model;
        assert_eq!(
            online_choices(true, &default)
                .iter()
                .filter(|id| **id == default)
                .count(),
            1
        );
        assert_eq!(online_choices(false, "custom-stt"), ["custom-stt"]);
        assert!(online_choices(true, "other-stt").contains(&"other-stt"));
    }
}
