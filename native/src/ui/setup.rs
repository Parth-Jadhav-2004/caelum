use super::setup_flow::Action;
use super::*;
use std::time::Instant;

const KEY_FORM_WIDTH: f32 = 600.;

#[derive(Default)]
pub(super) struct CardHover {
    transition: Option<(Instant, f32, bool)>,
}

impl CardHover {
    fn phase(&self, now: Instant) -> f32 {
        let Some((start, from, entering)) = self.transition else {
            return 0.;
        };
        let elapsed = now.duration_since(start).as_secs_f32() / 0.85;
        (from + if entering { elapsed } else { -elapsed }).clamp(0., 1.)
    }

    fn set(&mut self, entering: bool, now: Instant) {
        // Reverse from the current position even on a quick pass across both cards.
        self.transition = Some((now, self.phase(now), entering));
    }

    fn progress(&self, window: &Window) -> f32 {
        let t = self.phase(Instant::now());
        if self
            .transition
            .is_some_and(|(_, _, entering)| t != f32::from(entering))
        {
            window.request_animation_frame();
        }
        t * t * (3. - 2. * t)
    }
}

// Dotted contours scale with the width of each engine card.
fn landscape(local: bool, ink: Hsla, hover: f32) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let scale = 1. + 0.04 * hover;
            for column in 0..64 {
                let x = column as f32 / 63.;
                let ridge = if local {
                    (0.48 - (x - 0.26).abs() * 1.25).max(0.74 - (x - 0.72).abs() * 1.7)
                } else {
                    0.41 + 0.26 * (x * 8. + 0.5).sin() + 0.14 * x
                };
                for row in 0..16 {
                    let depth = row as f32 / 16.;
                    let y = 0.96 - ridge * (1. - depth) - 0.12 * (1. - depth);
                    let at = bounds.center()
                        + point(
                            bounds.size.width * ((x - 0.5) * scale),
                            bounds.size.height * ((y - 0.5) * scale) - px(5. * hover),
                        );
                    w.paint_quad(gpui::fill(
                        Bounds::new(at, size(px(1.6), px(1.6))),
                        ink.opacity(0.8 * (1. - depth)),
                    ));
                }
            }
        },
    )
    .w_full()
    .h(px(82.))
    .flex_shrink_0()
}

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
    fn categories(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut cards = if self.shell.width < 540. {
            vstack()
        } else {
            hstack().items_stretch()
        }
        .gap(px(14.));
        for (id, label, detail) in [
            (
                "online",
                "Cloud",
                "Use an API key. Your provider receives speech and vocabulary. Optional cleanup sends the transcript to your cleanup provider.",
            ),
            (
                "local",
                "Local",
                "Download once and dictate offline without a key. Audio stays on this computer with Cloud fallback off.",
            ),
        ] {
            let selected = self.draft.stt.engine == id;
            let index = usize::from(id == "local");
            let hover = self.wizard.card_hover[index].progress(window);
            cards = cards.child(
                vstack()
                    .focus_target()
                    .when(self.shell.width >= 540., |d| d.flex_1())
                    .id(id)
                    .role(Role::RadioButton)
                    .tab_index(0)
                    .aria_label(format!("{label}. {detail}"))
                    .aria_toggled(if selected {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .cursor_pointer()
                    .rounded(px(16.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(if selected {
                        p.ink
                    } else {
                        p.border.blend(p.ink.opacity(0.28 * hover))
                    })
                    .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                        v.wizard.card_hover[index].set(*over, Instant::now());
                        cx.notify();
                    }))
                    .bg(p.panel)
                    .keyboard_focus(p.keyboard_cues, move |d| d.border_2().border_color(p.ring))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.dispatch(Cmd::Choose("engine", id.into()), w, cx)
                    }))
                    .child(landscape(id == "local", p.ink, hover))
                    .child(
                        vstack()
                            .p(px(16.))
                            .gap(px(8.))
                            .child(
                                hstack()
                                    .justify_between()
                                    .child(strong(label, 20., p.ink))
                                    .when(selected, |d| d.child(glyph(Icon::Check, 18., p.ink))),
                            )
                            .child(text(detail, 14., p.quiet)),
                    ),
            );
        }
        cards
    }
    fn local_setup(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        vstack()
            .gap(px(12.))
            .child(
                hstack()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(title("Dictation language", p))
                    .child(self.preview_button("local-info", "Local", None, "", cx))
                    .child(space())
                    .child(self.dropdown(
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
                    )),
            )
            .child(self.models(window, cx))
    }
    fn service(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let (stt, cleanup) = self.provider_keys(cx);
        let model = self.value("cleanup-model", cx);
        let separate = !model.is_empty() && !cleanup.is_empty() && stt != cleanup;
        let other = separate && self.wizard.cleanup;
        let url = self.value("stt-url", cx);
        let endpoint = self.value("cleanup-url", cx);
        let endpoint = if endpoint.is_empty() {
            url.clone()
        } else {
            endpoint
        };
        let revealed = self.wizard.revealed;
        let info = if !other && stt != self.cfg.stt.key_env {
            "Enter a key or leave blank to use a saved key for this provider."
        } else {
            self.key_status[usize::from(other)].description()
        };
        let secret = if other {
            "cleanup-secret"
        } else {
            "stt-secret"
        };
        let provider = settings::provider_id(&url);
        let mut body = vstack().gap(px(16.)).child(
            hstack()
                .gap(px(12.))
                .child(title("Provider", p))
                .child(space())
                .child(self.dropdown(
                    "provider",
                    "Transcription provider",
                    provider,
                    settings::PROVIDERS,
                    cx,
                )),
        );
        if provider == "custom" {
            body = body
                .child(note(
                    "Use an OpenAI-compatible API with /models and /audio/transcriptions.",
                    p,
                ))
                .child(self.labeled("stt-url", "Base URL including API version"))
                .child(self.labeled("stt-model", "Transcription model ID"));
        }
        if model.is_empty() {
            body = body.child(note(
                "Cloud text cleanup is off. Only your speech provider receives the request.",
                p,
            ));
        }
        if separate {
            body = body.child(self.dropdown(
                "key-select",
                "Key to edit",
                if other { "cleanup" } else { "stt" },
                &[("stt", "Transcription"), ("cleanup", "Text cleanup")],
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
        if provider != "custom" && !other {
            let label = match provider {
                "openrouter" => "Get an OpenRouter key \u{2197}",
                "openai" => "Get an OpenAI key \u{2197}",
                _ => "Get a free Groq key \u{2197}",
            };
            body = body.child(hstack().child(InlineButton::plain(
                button(
                    p,
                    cx,
                    "get-key",
                    label,
                    Tone::Quiet,
                    Cmd::Wizard(Action::Console),
                ),
                label,
            )));
        }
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
        body.child(hstack().gap(px(8.)).flex_wrap().child(button(
            p,
            cx,
            "service-form",
            "Provider settings",
            Tone::Quiet,
            Cmd::Wizard(Action::Provider),
        )))
    }
    fn setup_microphone(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let open = self.expanded == Some("setup-mic");
        vstack().gap(px(18.))
            .child(text("Select Test microphone and say a few words.",14.,p.ink))
            .child(self.mic_meter())
            .child(hstack().gap(px(12.)).child(glyph(Icon::Mic,16.,p.quiet))
                .child(text(self.microphone_label("System default"),14.,p.ink).flex_1().truncate())
                .child(self.disclosure("setup-mic","Change mic",cx)))
            .when(open,|d|d.child(self.microphone_select(cx)))
            .when(!self.shell.mic_passed && !self.phase.busy(),|d| d.child(note("Allow microphone access in system settings. After connecting a microphone, reopen Change mic to refresh the list.",p)))
    }
    fn setup_practice(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let form = vstack().gap(px(14.));
        let line = hstack()
            .flex_wrap()
            .gap(px(8.))
            .child(text("Select Record practice", 14., p.ink))
            .when(self.shortcut.is_ok(), |d| {
                d.child(text(
                    if self.cfg.app.recording_mode == "toggle" {
                        "or press"
                    } else {
                        "or hold"
                    },
                    14.,
                    p.ink,
                ))
            })
            .when(self.shortcut.is_err(), |d| {
                d.child(text("or change shortcut", 14., p.quiet))
            })
            .child(self.shortcut_button(false, cx));
        let area = Textarea::new(&self.areas["practice"])
            .aria_label("Practice text")
            .appearance(false)
            .bordered(false)
            .p_0()
            .text_size(px(14.))
            .line_height(px(20.))
            .h(px(46.));
        form.child(line)
            .child(text(
                "“A little less typing, a little more room to think.”",
                14.,
                p.ink,
            ))
            .child(
                vstack()
                    .h(px(64.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .bg(p.panel)
                    .child(area),
            )
            .child(self.mic_meter().mt(px(5.)))
    }
    fn setup_ready(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let local = self.cfg.stt.engine == "local";
        let service = if local {
            "Local"
        } else {
            settings::provider_label(&self.cfg.stt.base_url)
        };
        let mic = self.microphone_label("System default");
        let shortcut = if self.shortcut.is_ok() {
            controls::format_hotkey(&self.cfg.app.hotkey)
        } else {
            "Record / Finish recording".into()
        };
        let mut summary = vstack().px(px(16.)).rounded(px(10.)).bg(p.panel);
        for (name, value, step) in [
            ("Service", service.to_owned(), 1),
            ("Microphone", mic, 0),
            ("Shortcut", shortcut, 3),
        ] {
            summary = summary.child(
                hstack()
                    .gap(px(12.))
                    .min_h(px(48.))
                    .when(step != 3, |d| d.border_b_1().border_color(p.border))
                    .child(text(name, 14., p.ink))
                    .when(step == 3 && self.shortcut.is_ok(), |d| {
                        d.child(space()).child(keycaps(&value, p, false))
                    })
                    .when(step != 3 || self.shortcut.is_err(), |d| {
                        d.child(text(value, 12., p.ink).flex_1().text_right().truncate())
                    })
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
    fn footer(&self, window: &Window, pad: f32, cx: &Context<Self>) -> Div {
        let p = self.p;
        let step = self.wizard.step;
        let local = !self.shell.manage_keys && self.draft.stt.engine == "local";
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
        if local
            && step > 2
            && let Some(m) = selected
        {
            if self.library.model_progress(m).is_some() || self.library.failed_partial(m) {
                footer = footer.child(self.model_card(m, true, None, window, cx));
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
                            Cmd::Model(if download { "download" } else { "use" }, m.id.clone()),
                        )),
                );
            }
        }
        if local && step == 3 && !practice {
            footer = footer.child(hstack().child(button(
                p,
                cx,
                "skip-practice",
                "Try it later",
                Tone::Quiet,
                Cmd::Wizard(Action::Skip),
            )));
        }
        if step >= 3 {
            for (name, storage) in &self.wizard.saved {
                let label = if name == &self.cfg.stt.key_env {
                    "Transcription key"
                } else {
                    "Cleanup key"
                };
                let message = format!("{label}: {}", storage.saved_notice());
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
        let (back, action) = if busy {
            ("Cancel", Action::CancelCheck)
        } else if manage {
            ("Close", Action::Back)
        } else if step > 0 {
            ("Back", Action::Back)
        } else {
            ("", Action::Back)
        };
        let enabled = !busy
            && match step {
                2 if local => selected.is_some_and(|m| self.model_available(m).is_none()),
                3 => {
                    if local {
                        self.local_ready()
                    } else {
                        self.provider_checked
                    }
                }
                _ => true,
            };
        let next = if busy {
            if step == 2 {
                "Checking…"
            } else {
                "Listening…"
            }
        } else if manage {
            "Save keys"
        } else {
            match step {
                0 if !self.shell.mic_passed => "Test microphone",
                2 if local && download => "Download and continue",
                2 if !local => "Check connection",
                4 => "Done",
                3 if !practice => "Record practice",
                _ => "Continue",
            }
        };
        footer.when(manage, |d| d.items_center()).child(
            hstack()
                .when(manage, |d| d.w_full().max_w(px(KEY_FORM_WIDTH)))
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
                .when(
                    step == 2 && local && (download || selected.is_none()) && !busy,
                    |d| {
                        d.child(button(
                            p,
                            cx,
                            "defer-model",
                            "Later",
                            Tone::Quiet,
                            Cmd::Wizard(Action::Defer),
                        ))
                    },
                )
                .child(button(
                    p,
                    cx,
                    if step == 2 && local && download {
                        "setup-download"
                    } else {
                        "setup-next"
                    },
                    next,
                    if enabled {
                        Tone::Primary
                    } else {
                        Tone::DisabledPrimary
                    },
                    if step == 0 && !self.shell.mic_passed {
                        Cmd::TestMic
                    } else {
                        Cmd::Wizard(Action::Next)
                    },
                )),
        )
    }
    pub(super) fn setup_sheet(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let heading = "Speech service";
        let description = "Use an OpenAI compatible service.";
        let close = Cmd::Wizard(Action::CloseSheet);
        let sheet = vstack()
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
        let fields = [
            ("stt-url", "Service URL"),
            ("stt-model", "Model"),
            ("cleanup-model", "Cloud cleanup model"),
        ];
        // Snap the entire block once. At fractional scales, snapping every
        // 14px label independently loses half a device pixel per row.
        let count = fields.len() as f32;
        let editors = vstack()
            .flex_shrink_0()
            .h(px(count * (14. + 8. + 36.) + (count - 1.) * 16.))
            .gap(px(16.))
            .children(
                fields
                    .map(|(id, label)| self.labeled(id, label).flex_1().justify_between().gap_0()),
            );
        let body = vstack().gap(px(16.)).p(px(16.));
        let delete = Cmd::Ask(
            "Remove the saved key?",
            "Dictation with this key will stop working.",
            Box::new(Cmd::RemoveKey(self.wizard.cleanup)),
        );
        sheet.child(
            body.child(
                vstack().gap(px(8.)).child(editors).child(
                    hstack()
                        .flex_wrap()
                        .gap_x(px(3.))
                        .child(note("Clear this field to skip sending transcripts to", p))
                        .child(
                            note(
                                format!(
                                    "{}.",
                                    if self.value("cleanup-url", cx).is_empty() {
                                        self.value("stt-url", cx)
                                    } else {
                                        self.value("cleanup-url", cx)
                                    }
                                ),
                                p,
                            )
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
        )
    }
    pub(super) fn setup(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let step = self.wizard.step;
        let pad: f32 = 24.;
        let local = self.draft.stt.engine == "local" && !self.shell.manage_keys;
        let (title, form) = match step {
            0 => ("Check your microphone", self.setup_microphone(cx)),
            1 => ("Choose how to dictate", self.categories(window, cx)),
            2 if local => ("Download a local model", self.local_setup(window, cx)),
            2 => (
                if self.shell.manage_keys {
                    "Manage keys"
                } else {
                    "Connect your provider"
                },
                self.service(cx),
            ),
            3 => ("Try dictation", self.setup_practice(cx)),
            _ => ("You're all set", self.setup_ready(cx)),
        };
        let page = vstack()
            .w_full()
            .flex_shrink_0()
            .px(px(pad))
            .when(self.shell.manage_keys, |d| {
                // The scroll viewport reserves a gutter on the right.
                d.pl(px(pad + scroll::GUTTER))
                    .max_w(px(KEY_FORM_WIDTH + 2. * pad + scroll::GUTTER))
            })
            .pt(px(pad))
            .pb(px(pad.min(32.)))
            .gap(px(24.))
            .when(step == 0, |d| d.child(brand(p, false)))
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
        vstack()
            .size_full()
            .child(self.viewport(page, cx))
            .child(self.footer(window, pad, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{CardHover, Duration, Instant};

    #[test]
    fn card_hover_reverses_without_jumping_and_stops_at_rest() {
        let mut hover = CardHover::default();
        let start = Instant::now();
        hover.set(true, start);
        let middle = start + Duration::from_millis(425);
        assert_eq!(hover.phase(middle), 0.5);
        hover.set(false, middle);
        assert_eq!(hover.phase(middle), 0.5);
        assert_eq!(hover.phase(start + Duration::from_secs(1)), 0.);
    }
}
