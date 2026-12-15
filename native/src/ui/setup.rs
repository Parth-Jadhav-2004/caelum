use super::models_view::bytes;
use super::setup_flow::Action;
use super::*;

const STEPS: [&str; 6] = [
    "Welcome & models",
    "Speech service",
    "Microphone",
    "Shortcut",
    "Practice",
    "Ready",
];
const TITLES: [&str; 6] = [
    "Welcome to Caelum",
    "Connect your speech service",
    "Check your microphone",
    "Choose your shortcut",
    "Try it",
    "You’re all set",
];
const ONLINE: &[u8] = &[0, 1, 2, 3, 4, 5];
const LOCAL: &[u8] = &[0, 2, 3, 4, 5];

// GPUI 0.3 has font features but no letter-spacing style. Shape each word
// once so the setup heading keeps Inter's kerning and wraps at word boundaries.
fn heading(title: &'static str, p: Palette, window: &Window) -> Stateful<Div> {
    let font = Font {
        weight: FontWeight::MEDIUM,
        features: FontFeatures(Arc::new(vec![("cv11".into(), 1), ("ss01".into(), 1)])),
        ..font("Inter")
    };
    let spacing = px(-0.025 * 28.);
    let shape = |s: &'static str| {
        window.text_system().shape_line(
            s.into(),
            px(28.),
            &[TextRun {
                len: s.len(),
                font: font.clone(),
                color: p.ink,
                ..Default::default()
            }],
            None,
        )
    };
    let space = shape(" ").width() + spacing;
    let words = title.split(' ').map(|word| {
        let line = shape(word);
        let width = line.width() + spacing * word.chars().count() as f32;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let y = bounds.origin.y + (bounds.size.height + line.ascent - line.descent) / 2.;
                let mut offset = bounds.origin.x;
                for run in &line.runs {
                    for glyph in &run.glyphs {
                        let at = point(offset + glyph.position.x, y);
                        let _ =
                            window.paint_glyph(at, run.font_id, glyph.id, line.font_size, p.ink);
                        offset += spacing;
                    }
                }
            },
        )
        .w(width)
        .h(px(32.))
        .flex_shrink_0()
    });
    hstack()
        .id("setup-title")
        .role(Role::Heading)
        .aria_label(title)
        .flex_shrink_0()
        .flex_wrap()
        .gap_x(space)
        .children(words)
}

impl Workspace {
    fn rail(&self, order: &[u8], pad: f32) -> Div {
        let p = self.p;
        let step = self.wizard.step;
        let mobile = self.shell.width < 768.;
        if mobile {
            return vstack()
                .flex_shrink_0()
                .px(px(24.))
                .py(px(20.))
                .h(px(74.))
                .bg(p.rail)
                .border_b_1()
                .border_color(p.border)
                .child(hstack().child(brand(p, false)));
        }
        let mut rail = vstack()
            .w(px((self.shell.width * 0.26).max(240.)))
            .h_full()
            .flex_shrink_0()
            .bg(p.rail)
            .border_r_1()
            .border_color(p.border)
            .p(px(pad))
            .child(hstack().h(px(33.)).flex_shrink_0().child(brand(p, false)));
        if !self.shell.manage_keys {
            let mut steps = vstack().gap(px(24.)).mt(px(48.));
            for (i, &target) in order.iter().enumerate() {
                let current = target == step;
                let badge = hstack()
                    .size(px(28.))
                    .rounded_full()
                    .justify_center()
                    .flex_shrink_0()
                    .when(current, |d| d.bg(p.ink))
                    .when(!current, |d| d.border_1().border_color(p.border))
                    .when(target < step, |d| d.child(glyph(Icon::Check, 14., p.quiet)))
                    .when(target >= step, |d| {
                        d.child(text(
                            (i + 1).to_string(),
                            12.,
                            if current { p.bg } else { p.quiet },
                        ))
                    });
                steps = steps.child(
                    hstack().gap(px(12.)).child(badge).child(
                        text(
                            STEPS[target as usize],
                            14.,
                            if current { p.ink } else { p.quiet },
                        )
                        .when(current, |d| d.font_weight(FontWeight::MEDIUM)),
                    ),
                );
            }
            rail = rail.child(steps);
        }
        rail.child(space()).child(note(
            if self.shell.manage_keys {
                "Manage the keys for your speech and cleanup services."
            } else {
                "A few small steps. Less typing from here on."
            },
            p,
        ))
    }
    fn check_box(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        checked: bool,
        cmd: Cmd,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        let label = label.into();
        hstack()
            .focus_target()
            .id(id)
            .tab_index(0)
            .role(Role::CheckBox)
            .aria_label(label.clone())
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .gap(px(12.))
            .cursor_pointer()
            .on_click(cx.listener(move |v, _, w, cx| v.dispatch(cmd.clone(), w, cx)))
            .child(
                hstack()
                    .size(px(24.))
                    .flex_shrink_0()
                    .justify_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if checked { p.primary } else { p.input })
                    .bg(if checked {
                        p.primary
                    } else if p.dark {
                        p.field_fill()
                    } else {
                        p.bg
                    })
                    .when(checked, |d| d.child(glyph(Icon::Check, 16., p.reverse))),
            )
            .child(text(label, 14., p.ink).flex_1())
            .keyboard_focus(p.keyboard_cues, move |s| s.border_1().border_color(p.ring))
    }
    fn welcome(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let local = self.draft.stt.engine == "local";
        let description = if local {
            "Download a model once. No API key needed."
        } else {
            "Use your provider key, or choose On this computer to dictate offline."
        };
        let row = if self.shell.width < 640. {
            vstack()
        } else {
            hstack().items_start()
        };
        let field = |name, control| {
            vstack()
                .gap(px(8.))
                .when(self.shell.width >= 640., |d| d.flex_1())
                .child(title(name, p))
                .child(control)
        };
        let mode = self.dropdown(
            "engine",
            "Transcribe with",
            &self.draft.stt.engine,
            &[("online", "Online"), ("local", "On this computer")],
            cx,
        );
        let mut row = row.gap(px(16.)).child(field("Transcribe with", mode));
        if local {
            row = row.child(field(
                "Dictation language",
                self.dropdown(
                    "language",
                    "Dictation language",
                    &self.value("language", cx),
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
            ));
        } else if self.shell.width >= 640. {
            row = row.child(space());
        }
        vstack().gap(px(24.)).child(hstack().flex_wrap().justify_between().gap(px(12.))
            .child(text("Use your dictation shortcut in the field where you want to write.",14.,p.quiet)).child(note(description,p)))
            .child(row).when(local,|d|d.child(vstack().gap(px(8.)).child(title("Choose a speech model",p))
                .child(note("Audio stays on this computer. Choose a model to download; no API key needed.",p)))
                .child(self.models(cx)))
    }
    fn service(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let stt = self.value("stt-name", cx);
        let cleanup = self.value("cleanup-name", cx);
        let model = self.value("cleanup-model", cx);
        let separate = !model.is_empty() && stt != cleanup;
        let other = separate && self.wizard.cleanup;
        let url = self.value("stt-url", cx);
        let endpoint = self.value("cleanup-url", cx);
        let who = if url.starts_with("https://api.groq.com/") {
            "Groq"
        } else {
            "this service"
        };
        let mut consent =
            format!("Send my voice to {who} with my custom vocabulary to turn it into text");
        if !model.is_empty() {
            consent.push_str(&format!(
                ", and send the transcript to {endpoint} for cleanup"
            ));
        }
        let revealed = self.wizard.revealed;
        let info = self.key_status[usize::from(other)].description();
        let secret = if other {
            "cleanup-secret"
        } else {
            "stt-secret"
        };
        let mut body = vstack().gap(px(24.));
        if separate {
            body = body.child(self.dropdown(
                "key-select",
                "Key to edit",
                if other { "cleanup" } else { "stt" },
                &[("stt", &stt), ("cleanup", &cleanup)],
                cx,
            ));
        }
        body = body.child(
            vstack()
                .gap(px(8.))
                .child(
                    text("API key", 14., p.ink)
                        .line_height(px(14.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    hstack()
                        .gap(px(8.))
                        .child(self.input(secret, "API key").flex_1())
                        .child(icon_button(
                            p,
                            cx,
                            "reveal-key",
                            if revealed { "Hide key" } else { "Reveal key" },
                            if revealed { Icon::EyeOff } else { Icon::Eye },
                            Cmd::Wizard(Action::Reveal),
                        )),
                )
                .child(note(info.to_owned(), p)),
        );
        if who == "Groq" {
            body = body.child(hstack().child(InlineButton::plain(
                button(
                    p,
                    cx,
                    "get-key",
                    "Get a free Groq key ↗",
                    Tone::Quiet,
                    Cmd::Wizard(Action::Console),
                ),
                "Get a free Groq key ↗",
            )));
        }
        body = body.child(self.check_box(
            "allow-audio",
            consent,
            self.online_consent,
            Cmd::Toggle("online-consent"),
            cx,
        ));
        if (model + &endpoint)
            .to_ascii_lowercase()
            .contains("contributor")
        {
            body = body.child(self.check_box(
                "allow-training",
                "Allow this Contributor model to train on my text",
                self.wizard.training,
                Cmd::Wizard(Action::Training),
                cx,
            ));
        }
        body.child(
            hstack()
                .gap(px(8.))
                .flex_wrap()
                .child(button(
                    p,
                    cx,
                    "processing-privacy",
                    "How your data is handled",
                    Tone::Quiet,
                    Cmd::Wizard(Action::Privacy),
                ))
                .child(button(
                    p,
                    cx,
                    "service-form",
                    "Use another service",
                    Tone::Quiet,
                    Cmd::Wizard(Action::Provider),
                )),
        )
    }
    fn setup_microphone(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let open = self.expanded == Some("setup-mic");
        let retry = !self.phase.busy() && !self.shell.mic_passed;
        vstack()
            .gap(px(24.))
            .child(text("Say a few words.", 14., p.ink))
            .child(self.mic_meter())
            .child(
                vstack()
                    .gap(px(16.))
                    .child(self.disclosure("setup-mic", "Change mic", cx))
                    .when(open, |d| d.child(self.microphone_select(cx).w(px(288.)))),
            )
            .when(retry, |d| {
                d.child(hstack().child(button(
                    p,
                    cx,
                    "retry-mic",
                    "Try microphone again",
                    Tone::Quiet,
                    Cmd::TestMic,
                )))
            })
    }
    fn setup_shortcut(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let toggle = self.draft.app.recording_mode == "toggle";
        let mut options = hstack()
            .id("setup-recording-mode")
            .role(Role::Group)
            .aria_label("Recording mode")
            .p(px(4.))
            .gap(px(4.))
            .rounded(px(10.))
            .bg(p.hover);
        for (mode, label) in [("hold", "Hold"), ("toggle", "Toggle")] {
            let active = self.draft.app.recording_mode == mode;
            options = options.child(InlineButton::plain(
                button(
                    p,
                    cx,
                    format!("mode-{mode}"),
                    label,
                    Tone::Quiet,
                    Cmd::Choose("mode", mode.into()),
                )
                .aria_toggled(if active {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .when(active, |d| d.bg(p.panel)),
                label,
            ));
        }
        let mut form = vstack()
            .gap(px(24.))
            .child(hstack().child(self.shortcut_button(true, cx)))
            .child(note("Press to change", p))
            .child(hstack().child(options))
            .child(text(
                if toggle {
                    "Press to talk. Press again to finish recording."
                } else {
                    "Hold to talk. Let go to finish recording."
                },
                14.,
                p.ink,
            ));
        if let Err(message) = &self.shortcut {
            form = form
                .child(text(message.clone(), 14., p.ink))
                .child(self.disclosure("shortcut-help", "Shortcut not working?", cx));
            if self.expanded == Some("shortcut-help") {
                form = form
                    .child(text("Add this command to a system shortcut.", 14., p.ink))
                    .child(
                        hstack()
                            .gap(px(12.))
                            .child(
                                text("caelum control toggle", 14., p.ink).font_family("monospace"),
                            )
                            .child(self.copy_button(
                                "command".into(),
                                "caelum control toggle".into(),
                                cx,
                            )),
                    );
            }
        }
        form
    }
    fn setup_practice(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut form = vstack().gap(px(24.));
        if self.cfg.stt.engine == "local" {
            form = form.child(note("Your practice recording stays on this computer.", p));
        } else if !self.online_consent {
            form = form.child(button(
                p,
                cx,
                "review-provider",
                "Review speech service",
                Tone::NeutralOn(p.bg),
                Cmd::Wizard(Action::Edit(1)),
            ));
        }
        let manual = self.shortcut.is_err();
        let instruction = if manual {
            "Choose Record practice and say:"
        } else {
            "Choose Record practice, or use your shortcut"
        };
        let mut line =
            hstack()
                .flex_wrap()
                .gap(px(4.))
                .min_h(px(21.))
                .child(text(instruction, 14., p.ink));
        if !manual {
            line = line
                .child(
                    text(controls::format_hotkey(&self.cfg.app.hotkey), 12., p.ink)
                        .font_family(if cfg!(windows) {
                            "Consolas"
                        } else {
                            "monospace"
                        })
                        .px(px(4.))
                        .h(px(20.))
                        .border_1()
                        .border_color(p.border)
                        .rounded(px(4.))
                        .line_height(px(18.)),
                )
                .child(text("and say:", 14., p.ink));
        }
        let area = Textarea::new(&self.areas["practice"])
            .aria_label("Practice text")
            .appearance(false)
            .bordered(false)
            .p_0()
            .text_size(px(14.))
            .line_height(px(20.))
            .h(px(94.));
        form.child(line)
            .child(text(
                "“A little less typing, a little more room to think.”",
                14.,
                p.ink,
            ))
            .child(
                vstack()
                    .h(px(128.))
                    .p(px(16.))
                    .rounded(px(10.))
                    .bg(p.panel)
                    .border_1()
                    .border_color(p.input)
                    .in_focus(move |s| s.border_color(p.ring))
                    .child(area),
            )
            .child(self.mic_meter().mt(px(5.)))
    }
    fn setup_ready(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let local = self.cfg.stt.engine == "local";
        let service = if local {
            "On this computer"
        } else if self.cfg.stt.base_url.contains("groq") {
            "Groq"
        } else {
            "Custom"
        };
        let mic = self.microphone_label("System default");
        let shortcut = if self.shortcut.is_ok() {
            controls::format_hotkey(&self.cfg.app.hotkey)
        } else {
            "Record / Finish recording".into()
        };
        let mut summary = vstack().px(px(16.)).rounded(px(10.)).bg(p.panel);
        for (name, value, step) in [
            ("Service", service.to_owned(), u8::from(!local)),
            ("Microphone", mic, 2),
            ("Shortcut", shortcut, 3),
        ] {
            summary = summary.child(
                hstack()
                    .gap(px(12.))
                    .min_h(px(48.))
                    .when(step != 3, |d| d.border_b_1().border_color(p.border))
                    .child(text(name, 14., p.ink))
                    .child(text(value, 12., p.ink).flex_1().text_right().truncate())
                    .child(
                        button(
                            p,
                            cx,
                            format!("edit-{name}"),
                            "Change",
                            Tone::Quiet,
                            Cmd::Wizard(Action::Edit(step)),
                        )
                        .aria_label(format!("Change {name}")),
                    ),
            );
        }
        vstack().gap(px(24.)).child(summary).child(self.check_box(
            "setup-login",
            "Start Caelum when I log in",
            self.wizard.login.unwrap_or(self.autostart),
            Cmd::Wizard(Action::Login),
            cx,
        ))
    }
    fn footer(&self, pad: f32, cx: &Context<Self>) -> Div {
        let p = self.p;
        let step = self.wizard.step;
        let local = self.draft.stt.engine == "local";
        let manage = self.shell.manage_keys;
        let busy = self.busy.is_some() || self.phase.busy();
        let practice = self.progress.checks.contains("practice");
        let selected = self.selected_model(&self.value("language", cx));
        let download = selected.is_some_and(|m| self.library.installed.get(&m.id) != Some(&true));
        let mut footer = vstack()
            .flex_shrink_0()
            .gap(px(16.))
            .border_t_1()
            .border_color(p.border)
            .px(px(pad))
            .py(px(20.));
        if local && let Some(m) = selected {
            if step == 0 && download {
                footer = footer.child(note(
                    format!("Download {} · {}", m.label, bytes(m.download_bytes)),
                    p,
                ));
            } else if step > 0 {
                if let Some(progress) = self.model_progress(m) {
                    footer = footer.child(
                        hstack()
                            .gap(px(8.))
                            .child(progress.flex_1())
                            .child(self.transfer_controls(m, p.bg, cx)),
                    );
                } else if self.library.loading.as_ref() == Some(&m.id) {
                    footer = footer.child(note("Loading speech model…", p));
                } else if let Some(error) = self.library.errors.get(&m.id) {
                    footer = footer.child(
                        hstack()
                            .gap(px(8.))
                            .child(note(error.clone(), p).flex_1())
                            .child(button(
                                p,
                                cx,
                                "retry-model",
                                "Try again",
                                Tone::NeutralOn(p.bg),
                                Cmd::Model(
                                    if download { "download-use" } else { "use" },
                                    m.id.clone(),
                                ),
                            )),
                    );
                }
            }
        }
        if local && step == 4 && !practice {
            footer = footer.child(hstack().child(button(
                p,
                cx,
                "skip-practice",
                "Try it later",
                Tone::Quiet,
                Cmd::Wizard(Action::Skip),
            )));
        }
        if step > 1 {
            for (name, storage) in &self.wizard.saved {
                let message = format!("{name}: {}", storage.saved_notice());
                let role = if *storage == credentials::Storage::File {
                    Role::Alert
                } else {
                    Role::Status
                };
                footer = footer.child(
                    text(message.clone(), 14., p.ink)
                        .id(format!("saved-{name}"))
                        .role(role)
                        .aria_label(message),
                );
            }
        }
        let (back, action) = if busy && step > 0 {
            ("Cancel", Action::CancelCheck)
        } else if manage {
            ("Close", Action::Back)
        } else if step > 0 {
            ("Back", Action::Back)
        } else if local {
            ("Continue without a model", Action::Defer)
        } else {
            ("", Action::Back)
        };
        let enabled = !busy
            && match step {
                0 if local => selected.is_some_and(|m| self.model_available(m).is_none()),
                1 => self.online_consent,
                2 => self.shell.mic_passed,
                4 => {
                    if local {
                        self.local_ready()
                    } else {
                        self.online_consent
                    }
                }
                _ => true,
            };
        let next = if busy {
            if step == 1 {
                "Checking…"
            } else {
                "Listening…"
            }
        } else if manage {
            "Save keys"
        } else {
            match step {
                0 if !local => "Get started",
                0 if download => "Download and continue",
                5 => "Done",
                4 if !practice => "Record practice",
                3 if !self.native_shortcut() && self.shortcut.is_err() => {
                    "Use Record / Finish recording"
                }
                _ => "Continue",
            }
        };
        footer.child(
            hstack()
                .flex_shrink_0()
                .justify_between()
                .gap(px(12.))
                .when(!back.is_empty(), |d| {
                    d.child(button(
                        p,
                        cx,
                        "setup-back",
                        back,
                        Tone::Quiet,
                        Cmd::Wizard(action),
                    ))
                })
                .child(space())
                .child(button(
                    p,
                    cx,
                    "setup-next",
                    next,
                    if enabled {
                        Tone::Primary
                    } else {
                        Tone::DisabledPrimary
                    },
                    Cmd::Wizard(Action::Next),
                )),
        )
    }
    pub(super) fn setup_sheet(&self, advanced: bool, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let heading = if advanced {
            "Speech service"
        } else {
            "How your data is handled"
        };
        let description = if advanced {
            "Use an OpenAI compatible service.".to_owned()
        } else {
            self.privacy_text()
        };
        let close = Cmd::Wizard(Action::CloseSheet);
        let mut sheet = vstack()
            .id("setup-sheet")
            .role(Role::Dialog)
            .aria_label(heading)
            .occlude()
            .h_full()
            .w(relative(0.75))
            .max_w(px(384.))
            .overflow_y_scroll()
            .focus_viewport(&self.shell.sheet_scroll)
            .bg(p.bg)
            .border_l_1()
            .border_color(p.border)
            .shadow_lg()
            .gap(px(16.))
            .on_mouse_down_out(cx.listener(|v, _, w, cx| {
                if v.confirm.is_none() {
                    v.dispatch(Cmd::Wizard(Action::CloseSheet), w, cx);
                }
            }))
            .child(
                vstack()
                    .p(px(16.))
                    .child(
                        div().h(px(21. + 6.)).child(
                            hstack()
                                .child(strong(heading, 14., p.ink).h(px(21.)).line_height(px(21.)))
                                .child(space())
                                .child(
                                    icon_button(p, cx, "close-sheet", "Close", Icon::X, close)
                                        .size(px(16.))
                                        .track_focus(&self.overlay[0]),
                                ),
                        ),
                    )
                    .child(text(description, 14., p.quiet)),
            );
        if advanced {
            let fields = [
                ("stt-url", "Service URL"),
                ("stt-model", "Model"),
                ("stt-name", "Key name"),
                ("cleanup-model", "Online cleanup model"),
            ];
            // Snap the entire block once. At fractional scales, snapping every
            // 14px label independently loses half a device pixel per row.
            let count = fields.len() as f32;
            let editors =
                vstack()
                    .flex_shrink_0()
                    .h(px(count * (14. + 8. + 36.) + (count - 1.) * 16.))
                    .gap(px(16.))
                    .children(fields.map(|(id, label)| {
                        self.labeled(id, label).flex_1().justify_between().gap_0()
                    }));
            let body = vstack().gap(px(16.)).p(px(16.));
            let delete = Cmd::Ask(
                "Remove the saved key?",
                "Dictation with this key will stop working.",
                Box::new(Cmd::RemoveKey(self.wizard.cleanup)),
            );
            sheet = sheet.child(
                body.child(
                    vstack().gap(px(8.)).child(editors).child(
                        hstack()
                            .flex_wrap()
                            .gap_x(px(3.))
                            .child(note("Clear this field to skip sending transcripts to", p))
                            .child(
                                note(format!("{}.", self.value("cleanup-url", cx)), p)
                                    .flex_shrink_0()
                                    .max_w_full(),
                            ),
                    ),
                )
                .child(
                    hstack().child(InlineButton::plain(
                        button(
                            p,
                            cx,
                            "remove-service-key",
                            "Remove saved key",
                            Tone::Quiet,
                            delete,
                        )
                        .track_focus(&self.overlay[2]),
                        "Remove saved key",
                    )),
                )
                .when_some(self.notice.as_ref(), |d, (s, _)| {
                    d.child(text(s.clone(), 14., p.ink))
                }),
            );
        }
        sheet
    }
    pub(super) fn setup(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let step = self.wizard.step;
        let order = if self.draft.stt.engine == "local" {
            LOCAL
        } else {
            ONLINE
        };
        let index = order.iter().position(|i| *i == step).unwrap_or_default() + 1;
        let mobile = self.shell.width < 768.;
        let pad = if mobile {
            24.
        } else if self.shell.width < 1024. {
            32.
        } else {
            48.
        };
        let manage = self.shell.manage_keys;
        let mut header = vstack()
            .flex_shrink_0()
            .gap(px(16.))
            .px(px(pad))
            .pt(px(pad));
        if manage {
            header = header.child(note("Speech service", p));
        } else {
            let label = format!("Step {index} of {} · {}", order.len(), STEPS[step as usize]);
            header = header.child(note(label, p)).child(
                div()
                    .id("setup-progress")
                    .role(Role::ProgressIndicator)
                    .aria_label(format!("Setup step {index} of {}", order.len()))
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(order.len() as f64)
                    .aria_numeric_value(index as f64)
                    .h(px(4.))
                    .bg(solid(p.bg, p.primary, 0.2))
                    .rounded_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(index as f32 / order.len() as f32))
                            .bg(p.primary),
                    ),
            );
        }
        let title = if manage {
            "Manage keys"
        } else {
            TITLES[step as usize]
        };
        let form = match step {
            0 => self.welcome(cx),
            1 => self.service(cx),
            2 => self.setup_microphone(cx),
            3 => self.setup_shortcut(cx),
            4 => self.setup_practice(cx),
            _ => self.setup_ready(cx),
        };
        let page = vstack()
            .w_full()
            .flex_shrink_0()
            .px(px(pad))
            .pt(px(pad))
            .pb(px(pad.min(32.)))
            .gap(px(24.))
            .child(heading(title, p, window))
            .child(form.flex_shrink_0())
            .when_some(self.notice.as_ref(), |d, (s, _)| {
                d.child(
                    text(s.clone(), 14., p.ink)
                        .id("setup-message")
                        .role(Role::Status)
                        .aria_label(s.clone()),
                )
            });
        let main = vstack()
            .min_h_0()
            .flex_1()
            .when(!mobile, |d| d.h_full())
            .child(header)
            .child(self.viewport(page, cx))
            .child(self.footer(pad, cx));
        let layout = if mobile {
            vstack()
        } else {
            hstack().items_start()
        };
        layout.size_full().child(self.rail(order, pad)).child(main)
    }
}
