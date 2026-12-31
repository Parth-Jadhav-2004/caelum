use super::*;

pub(super) const PROVIDERS: &[(&str, &str)] = &[
    ("groq", "Groq"),
    ("openrouter", "OpenRouter"),
    ("openai", "OpenAI"),
    ("custom", "Custom provider"),
];

pub(super) const LANGUAGES: &[(&str, &str)] = &[
    ("", "Auto"),
    ("af", "Afrikaans"),
    ("sq", "Albanian"),
    ("am", "Amharic"),
    ("ar", "Arabic"),
    ("hy", "Armenian"),
    ("as", "Assamese"),
    ("az", "Azerbaijani"),
    ("ba", "Bashkir"),
    ("be", "Belarusian"),
    ("bn", "Bengali"),
    ("bs", "Bosnian"),
    ("bg", "Bulgarian"),
    ("my", "Burmese"),
    ("yue", "Cantonese"),
    ("zh", "Chinese"),
    ("zh-Hant", "Chinese (Traditional)"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("et", "Estonian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("ka", "Georgian"),
    ("de", "German"),
    ("el", "Greek"),
    ("gu", "Gujarati"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("is", "Icelandic"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("kn", "Kannada"),
    ("kk", "Kazakh"),
    ("km", "Khmer"),
    ("ko", "Korean"),
    ("ku", "Kurdish"),
    ("ky", "Kyrgyz"),
    ("lo", "Lao"),
    ("lv", "Latvian"),
    ("lt", "Lithuanian"),
    ("mk", "Macedonian"),
    ("ms", "Malay"),
    ("ml", "Malayalam"),
    ("mt", "Maltese"),
    ("mr", "Marathi"),
    ("mn", "Mongolian"),
    ("no", "Norwegian"),
    ("or", "Odia"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pa", "Punjabi"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sr", "Serbian"),
    ("si", "Sinhala"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("tg", "Tajik"),
    ("ta", "Tamil"),
    ("tt", "Tatar"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("tk", "Turkmen"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("uz", "Uzbek"),
    ("vi", "Vietnamese"),
];

pub(super) fn provider_id(url: &str) -> &'static str {
    match url.trim().trim_end_matches('/') {
        online::GROQ => "groq",
        online::OPENROUTER => "openrouter",
        online::OPENAI => "openai",
        _ => "custom",
    }
}

pub(super) fn provider_label(url: &str) -> &'static str {
    PROVIDERS
        .iter()
        .find(|(id, _)| *id == provider_id(url))
        .unwrap()
        .1
}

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
            " · Saved for Cloud"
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

fn connection_label(busy: Option<&str>) -> &'static str {
    if busy == Some(PROVIDER_CHECK) {
        "Checking…"
    } else {
        "Test connection"
    }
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
            Tab::Appearance,
            Tab::Shortcuts,
            Tab::Application,
            Tab::Updates,
            Tab::Advanced,
            Tab::About,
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
            .h(px(32.))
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
            Tab::Shortcuts => self.shortcuts(cx),
            Tab::Application => self.application(cx),
            Tab::Appearance => self.appearance(cx),
            Tab::Advanced => self.advanced(cx),
            Tab::Updates => self.updates(cx),
            Tab::About => self.about(cx),
        }
    }
    fn about(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut page = vstack().child(self.setting(
            "Caelum",
            "",
            note(self.display_version.clone(), p),
            false,
        ));
        for (id, label, document) in [
            (
                "app-license",
                "Caelum license",
                include_str!("../../../LICENSE"),
            ),
            (
                "third-party-notices",
                "Third-party notices",
                include_str!("../../../THIRD_PARTY_NOTICES.md"),
            ),
        ] {
            let expanded = self.expanded == Some(id);
            let action = if expanded { "Hide" } else { "View" };
            let toggle = button(p, cx, id, action, Tone::NeutralOn(p.bg), Cmd::Expand(id))
                .aria_label(format!("{action} {label}"))
                .aria_expanded(expanded);
            page = page.child(self.setting(label, "", toggle, true));
            if expanded {
                let paragraphs = document.replace("\r\n", "\n");
                for block in paragraphs.trim().split("\n\n") {
                    let heading = block.starts_with('#');
                    let body = block.trim_start_matches('#').trim().replace('`', "");
                    let body = if body.starts_with("- ") {
                        body
                    } else {
                        body.replace('\n', " ")
                    };
                    page = page.child(
                        text(body, 14., p.ink)
                            .flex_shrink_0()
                            .pb(px(10.))
                            .when(heading, |d| d.font_weight(FontWeight::MEDIUM)),
                    );
                }
            }
        }
        page
    }
    fn shortcuts(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let toggle = self.draft.app.recording_mode == "toggle";
        vstack()
            .child(self.setting(
                "Push to talk",
                "",
                self.mode_button(toggle, false, cx),
                false,
            ))
            .child(self.setting(
                "Toggle recording",
                "",
                self.mode_button(!toggle, false, cx),
                false,
            ))
            .child(self.setting("Cancel recording", "", keycaps("Esc", p, false), true))
            .when(!self.draft.app.alternate_hotkey.is_empty(), |d| {
                d.child(note(
                    if toggle {
                        "Select Push to talk and press Backspace to clear it."
                    } else {
                        "Select Toggle recording and press Backspace to clear it."
                    },
                    p,
                ))
            })
            .when_some(self.shortcut.as_ref().err(), |d, e| {
                d.child(note(e.clone(), p))
            })
    }
    fn audio_preferences(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let lang = self.value("language", cx);
        vstack()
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
                self.dropdown("language", "Language", &lang, LANGUAGES, cx),
                true,
            ))
    }
    pub(super) fn models_page(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let s = &self.draft.stt;
        let online = s.engine == "online";
        let url = self.value("stt-url", cx);
        let groq = provider_id(&url) == "groq";
        let provider = provider_label(&url);
        let configured = self.value("stt-model", cx);
        let mut cards = vstack()
            .id("engine-cards")
            .role(Role::RadioGroup)
            .aria_label("Cloud models")
            .gap(px(8.));
        let columns = self.model_layout();
        let choices = online_choices(groq, &configured);
        let columns = columns.min(choices.len());
        for (row_index, chunk) in choices.chunks(columns).enumerate() {
            let mut row = hstack().gap(px(8.)).items_stretch();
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
                let selection = hstack()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(48.))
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
                    .px(px(12.))
                    .py(px(6.))
                    .pr(px(40.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if selected { p.ink } else { p.border })
                    .when(selected, |d| d.bg(p.panel))
                    .cursor_pointer()
                    .hover(move |d| d.bg(p.hover))
                    .keyboard_focus(p.keyboard_cues, move |d| d.border_color(p.ring).border_2())
                    .child(model_preview::logo(if groq { id } else { "" }, p))
                    .child(
                        text(name.to_owned(), 14., p.ink)
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .on_click(cx.listener(move |v, _, w, cx| v.dispatch(command.clone(), w, cx)));
                let preview =
                    self.preview_button(&format!("cloud-{index}"), name, None, &description, cx);
                row = row.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .child(selection)
                        .child(div().absolute().right(px(8.)).top(px(11.)).child(preview)),
                );
            }
            for _ in chunk.len()..columns {
                row = row.child(space());
            }
            cards = cards.child(row);
        }
        let view = vstack()
            .gap(px(8.))
            .child(
                hstack()
                    .gap(px(5.))
                    .child(title("Cloud", p))
                    .child(self.preview_button("cloud-info", "Cloud", None, "", cx)),
            )
            .child(cards)
            .child(
                hstack()
                    .mt(px(6.))
                    .gap(px(5.))
                    .child(title("Local", p))
                    .child(self.preview_button("local-info", "Local", None, "", cx)),
            )
            .child(self.models(window, cx));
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
                ("online", "Use Cloud"),
            ];
            let warning = "Use Cloud sends speech and vocabulary to your provider if the model fails to load. Unclear speech alone never triggers an upload.";
            let explanation = "Local dictation uses built-in rules for Vocabulary replacements, clear English lists and spoken formatting commands. No text model is needed.";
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
            let provider = provider_id(&url);
            let check = InlineButton::icon(
                p,
                cx,
                "test-online",
                connection_label(self.busy),
                if self.busy.is_some() {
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
                    PROVIDERS,
                    cx,
                ),
                false,
            ))
            .child(self.setting("Cloud refinement", "", settings, false))
            .child(self.setting(
                "Connection",
                "",
                hstack().gap(px(8.)).flex_wrap().child(check).child(keys),
                false,
            ))
            .child(self.setting(
                "When Cloud is unavailable",
                "",
                self.dropdown("fallback", "Cloud fallback", &s.fallback, &fallback, cx),
                false,
            ))
            .child(self.provider_fields(false, cx))
        }
    }
    fn application(&self, cx: &Context<Self>) -> Div {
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
            .child(self.setting(
                "Automatically install updates",
                if cfg!(windows) { "Install verified Stable updates on idle startup. Nightly requires confirmation." } else { "Verified releases only. Your system may request approval." },
                toggle(
                    p,
                    cx,
                    "Automatically install updates",
                    d.auto_install,
                    Cmd::Toggle("auto-install"),
                ),
                false,
            ))
            .child(self.setting(
                "Launch on login",
                "",
                toggle(p, cx, "Launch on login", self.autostart, Cmd::Startup),
                false,
            ))
            .child(self.setting(
                history,
                "Only transcripts are saved. Audio is never kept in history.",
                toggle(p, cx, history, d.history_enabled, Cmd::Toggle("history")),
                false,
            ))
            .child(self.setting(
                "Keep transcripts for",
                "",
                self.dropdown(
                    "retention",
                    "Keep transcripts for",
                    &retention,
                    &choices,
                    cx,
                ),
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
    pub(super) fn theme_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.theme_focus.iter().position(|h| h.is_focused(w)) else {
            return false;
        };
        let next = match key {
            "right" | "down" => (i + 1) % 3,
            "left" | "up" => (i + 2) % 3,
            "home" => 0,
            "end" => 2,
            _ => return false,
        };
        w.focus(&self.theme_focus[next], cx);
        self.dispatch(
            Cmd::Choose("appearance", ["system", "light", "dark"][next].into()),
            w,
            cx,
        );
        true
    }
    fn theme_picker(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let mut group = hstack()
            .id("themes")
            .role(Role::RadioGroup)
            .aria_label("Theme")
            .gap(px(10.))
            .py(px(8.));
        for (i, (value, label)) in [("system", "Auto"), ("light", "Light"), ("dark", "Dark")]
            .into_iter()
            .enumerate()
        {
            let selected = self.draft.desktop.theme == value;
            let dark = i == 2;
            let panel = rgb(if dark { 0x111112 } else { 0xffffff });
            let faint = rgb(if dark { 0x2c2c30 } else { 0xebebf0 });
            let strong = rgb(if dark { 0x4a4a50 } else { 0xd6d6de });
            let tile = rgb(if dark { 0x232326 } else { 0xf2f2f6 });
            let bar =
                |width: f32, color: Rgba| div().rounded_full().h(px(3.)).w(px(width)).bg(color);
            let side = vstack()
                .w(px(23.))
                .h_full()
                .p(px(4.))
                .gap(px(5.))
                .child(
                    hstack()
                        .gap(px(2.))
                        .children((0..3).map(|_| div().rounded_full().size(px(3.)).bg(faint))),
                )
                .child(bar(16., strong))
                .child(bar(12., faint))
                .child(bar(17., faint));
            let body =
                vstack()
                    .flex_1()
                    .h_full()
                    .mt(px(4.))
                    .rounded_tl(px(5.))
                    .p(px(6.))
                    .gap(px(4.))
                    .bg(panel)
                    .child(bar(13., strong))
                    .child(bar(22., faint))
                    .child(hstack().gap(px(3.)).children(
                        (0..3).map(|_| div().flex_1().rounded(px(3.)).h(px(10.)).bg(tile)),
                    ))
                    .child(div().h(px(24.)).rounded(px(3.)).bg(tile));
            let preview = hstack()
                .overflow_hidden()
                .rounded(px(10.))
                .h(px(60.))
                .w_full()
                .items_end()
                .pl(px(9.))
                .pt(px(9.))
                .bg(rgb(if dark { 0x262626 } else { 0xf4f4f9 }))
                .child(
                    hstack()
                        .items_start()
                        .rounded_tl(px(6.))
                        .size_full()
                        .bg(rgb(if i == 1 { 0xfafafc } else { 0x1c1c1e }))
                        .child(side)
                        .child(body),
                );
            let option = vstack()
                .focus_target()
                .flex_1()
                .max_w(px(104.))
                .gap(px(3.))
                .items_center()
                .cursor_pointer()
                .id(("theme", i))
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_toggled(if selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .track_focus(&self.theme_focus[i].clone().tab_stop(selected))
                .child(
                    div()
                        .w_full()
                        .p(px(3.))
                        .rounded(px(14.))
                        .border_2()
                        .border_color(if selected {
                            p.ink.opacity(0.5)
                        } else {
                            transparent_black()
                        })
                        .child(preview),
                )
                .child(text(label, 12., if selected { p.ink } else { p.quiet }))
                .keyboard_focus(p.keyboard_cues, |d| {
                    d.border_1().border_color(rgb(0xfc4c01))
                })
                .on_click(cx.listener(move |v, _, w, cx| {
                    v.dispatch(Cmd::Choose("appearance", value.into()), w, cx)
                }));
            group = group.child(option);
        }
        group
    }
    fn appearance(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        vstack()
            .child(title("Theme", p))
            .child(self.theme_picker(cx))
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
        let mut body = vstack()
            .gap(px(16.))
            .child(self.audio_preferences(cx))
            .child(self.provider_fields(true, cx));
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
        let (name, url, model) = if cleanup {
            ("Cloud text cleanup", "cleanup-url", "cleanup-model")
        } else {
            ("Cloud transcription", "stt-url", "stt-model")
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
            .when(cleanup, |d| {
                d.child(
                    hstack()
                        .gap(px(12.))
                        .flex_wrap()
                        .child(text("Reasoning effort", 14., p.ink).font_weight(FontWeight::MEDIUM))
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
                        )),
                )
            })
    }
    fn updates(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = &self.draft.desktop;
        let mut page = vstack()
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
        page = self.release_row(page, cx).when(!d.auto_install, |page| {
            page.child(self.setting(
                "Check updates when Caelum opens",
                if cfg!(windows) {
                    "Check again every six hours. Stable updates download automatically."
                } else {
                    ""
                },
                toggle(
                    p,
                    cx,
                    "Check updates on launch",
                    d.check_updates,
                    Cmd::Toggle("updates"),
                ),
                false,
            ))
        });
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
    fn setup_and_advanced_offer_every_tinyasr_language() {
        let options = super::LANGUAGES;
        assert_eq!(options[0], ("", "Auto"));
        assert!(options[1..].windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert!(options.contains(&("uk", "Ukrainian")));
        assert!(options.contains(&("zh-Hant", "Chinese (Traditional)")));
        for pack in crate::models::catalog()
            .iter()
            .filter(|m| m.runtime == "tinyasr")
        {
            for code in &pack.languages {
                assert!(options.iter().any(|(id, _)| id == code), "Missing {code}");
            }
        }
    }

    #[test]
    fn file_checks_do_not_label_the_connection_as_checking() {
        assert_eq!(super::connection_label(None), "Test connection");
        assert_eq!(
            super::connection_label(Some(super::MODEL_CHECK)),
            "Test connection"
        );
        assert_eq!(
            super::connection_label(Some(super::PROVIDER_CHECK)),
            "Checking…"
        );
    }

    #[test]
    fn key_warning_preserves_online_model_status() {
        for key in [Storage::Missing, Storage::Unavailable] {
            assert_eq!(
                online_description("Groq", false, true, key),
                "Groq · Saved for Cloud · Add a key in Manage keys"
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
            "Groq · Saved for Cloud"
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
