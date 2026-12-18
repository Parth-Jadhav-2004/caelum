use super::*;

// GPUI Component exposes selection fill but one foreground for the entire
// input. A fully selected value can invert both. For a partial selection,
// retain the field ink and use the same translucent primary as other text.
#[derive(IntoElement)]
struct Editable {
    state: Entity<InputState>,
    label: &'static str,
    disabled: bool,
    palette: Palette,
}
impl RenderOnce for Editable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let state = self.state.read(cx);
        let invert = window.is_window_active()
            && state.focus_handle(cx).is_focused(window)
            && !state.selected_range().is_empty()
            && state.selected_range() == (0..state.text().len());
        let field = RenderOnce::render(
            Input::new(&self.state)
                .aria_label(self.label)
                .appearance(false)
                .focus_bordered(false)
                .px_0()
                .text_size(px(14.))
                .text_color(if invert { p.reverse } else { p.ink })
                .h(px(34.))
                .disabled(self.disabled),
            window,
            cx,
        )
        .into_any_element();
        if invert {
            self.state.update(cx, |state, _| {
                state.set_editor_style(gpui_base::input::InputEditorStyle {
                    selection: p.primary,
                    foreground: p.reverse,
                    muted_foreground: p.quiet,
                    caret: p.reverse,
                    background: p.bg,
                    border: p.input,
                    ..Default::default()
                });
            });
        }
        field
    }
}

fn focus_ring(d: Div, p: Palette) -> Div {
    // The 2px outline starts outside the existing 3px band. The
    // positioned child starts at the inside edge of the 1px field border.
    d.relative()
        .border_color(p.ring)
        .shadow(vec![
            BoxShadow::new(px(0.), px(0.), p.ring.opacity(0.5)).spread_radius(px(3.)),
        ])
        .child(
            div()
                .absolute()
                .top(px(-6.))
                .bottom(px(-6.))
                .left(px(-6.))
                .right(px(-6.))
                .rounded(px(13.))
                .border_2()
                .border_color(p.ring),
        )
}

fn values(cfg: &Config) -> Vec<(&'static str, &'static str, String)> {
    let Config {
        app: a,
        stt: s,
        cleanup: c,
        desktop: d,
    } = cfg;
    vec![
        ("hotkey", "CTRL + SUPER", a.hotkey.clone()),
        (
            "language",
            "Automatic, or enter a language code",
            s.language.clone(),
        ),
        ("stt-url", "Speech API base URL", s.base_url.clone()),
        ("stt-model", "Speech model", s.model.clone()),
        ("stt-name", "Speech key name", s.key_env.clone()),
        ("cleanup-url", "Refinement API base URL", c.base_url.clone()),
        (
            "cleanup-model",
            "Leave blank to turn refinement off",
            c.model.clone(),
        ),
        ("cleanup-name", "Refinement key name", c.key_env.clone()),
        ("threads", "0 for automatic", s.local_threads.to_string()),
        ("idle", "0 to keep loaded", s.local_idle_seconds.to_string()),
        (
            "local-timeout",
            "Local timeout in seconds",
            s.local_timeout_seconds.to_string(),
        ),
        (
            "timeout",
            "Network timeout in seconds",
            s.timeout_seconds.to_string(),
        ),
        (
            "cleanup-timeout",
            "Refinement timeout",
            c.timeout_seconds.to_string(),
        ),
        (
            "chunk",
            "Chunk length in seconds",
            s.chunk_seconds.to_string(),
        ),
        (
            "overlap",
            "Overlap in seconds",
            s.overlap_seconds.to_string(),
        ),
        ("concurrency", "1–3", s.concurrency.to_string()),
        ("limit", "1–600", a.max_recording_seconds.to_string()),
        ("minimum", "100–2000", a.minimum_recording_ms.to_string()),
        ("retry", "1–300", a.retry_expiry_seconds.to_string()),
        ("silence", "−90 to −30", a.silence_dbfs.to_string()),
        ("retention", "1–3650", d.retention_days.to_string()),
        ("price", "0 for unknown", d.stt_usd_per_hour.to_string()),
    ]
}
impl Workspace {
    fn field_focus(&mut self, id: &'static str, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Focus => self.shell.focused_field = Some(id),
            InputEvent::Blur if self.shell.focused_field == Some(id) => {
                self.shell.focused_field = None
            }
            _ => return,
        }
        cx.notify();
    }
    pub(super) fn make_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for id in ["correction", "spelling", "practice"] {
            let field = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .rows(if id == "practice" { 4 } else { 2 })
                    .placeholder(if id == "practice" {
                        "Your words will appear here"
                    } else {
                        ""
                    })
            });
            cx.subscribe(&field, move |view, _, event: &InputEvent, cx| {
                view.field_focus(id, event, cx);
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            self.areas.insert(id, field);
        }
        let mut inputs = values(&self.cfg);
        let configs = inputs.len();
        for (name, hint) in [
            ("stt-secret", "Paste your key"),
            ("cleanup-secret", "Paste your key"),
            ("command", "Go to…"),
            ("query", "Search"),
            ("word", "Add a word"),
            ("heard", "When I say"),
            ("replacement", "Replace with"),
            ("find-model", "Filter models"),
        ] {
            inputs.push((name, hint, String::new()));
        }
        for (index, (id, hint, value)) in inputs.into_iter().enumerate() {
            let field = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint)
                    .default_value(value)
                    .masked(id.ends_with("-secret"))
            });
            cx.subscribe_in(
                &field,
                w,
                move |view, field, event: &InputEvent, window, cx| {
                    view.field_focus(id, event, cx);
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    if id == "command" {
                        view.shell.index = 0;
                    }
                    if id == "query" {
                        view.query = field.read(cx).value().to_string();
                        view.limit = 50;
                        view.opened = None;
                        let revision = view.activity.begin();
                        cx.spawn_in(window, async move |weak, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(130))
                                .await;
                            let _ = weak.update_in(cx, |view, w, cx| {
                                if view.activity.current(revision) {
                                    view.refresh(w, cx);
                                }
                            });
                        })
                        .detach();
                    } else if index < configs {
                        view.dirty = true;
                        if id == "hotkey" {
                            view.end_test();
                        }
                        view.schedule_save(window, cx);
                    }
                    cx.notify();
                },
            )
            .detach();
            self.fields.insert(id, field);
        }
    }
    pub(super) fn value(&self, id: &str, cx: &App) -> String {
        if let Some(field) = self.areas.get(id) {
            return field.read(cx).value().to_string();
        }
        self.fields[id].read(cx).value().to_string()
    }
    pub(super) fn put(
        &self,
        id: &str,
        value: impl Into<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.into();
        if let Some(area) = self.areas.get(id) {
            area.update(cx, |s, cx| s.set_value(value, w, cx));
            return;
        }
        if self.fields[id].read(cx).value().as_ref() != value {
            self.fields[id].update(cx, |s, cx| s.set_value(value, w, cx));
        }
    }
    pub(super) fn area(&self, id: &'static str, label: &'static str, height: f32) -> Div {
        let p = self.p;
        let field = Textarea::new(&self.areas[id])
            .aria_label(label)
            .appearance(false)
            .bordered(false)
            .p_0()
            .text_size(px(14.))
            .line_height(px(20.))
            .h(px(height - 18.));
        vstack()
            .gap(px(5.))
            .when(!label.is_empty(), |d| {
                d.child(text(label, 14., p.ink).font_weight(FontWeight::MEDIUM))
            })
            .child(
                vstack()
                    .focus_target()
                    .h(px(height))
                    .rounded(px(8.))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.border)
                    .when(
                        p.keyboard_cues && self.shell.focused_field == Some(id),
                        |d| focus_ring(d, p),
                    )
                    .px(px(8.))
                    .py(px(8.))
                    .child(field),
            )
    }
    pub(super) fn input(&self, id: &'static str, label: &'static str) -> Div {
        let p = self.p;
        let field = Editable {
            state: self.fields[id].clone(),
            label,
            disabled: self.busy.is_some() && id != "query",
            palette: p,
        };
        hstack()
            .w_full()
            .min_w_0()
            .h(px(36.))
            .gap(px(8.))
            .px(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.input)
            .when(p.dark && id != "command", |d| d.bg(p.field_fill()))
            .when(
                p.keyboard_cues && self.shell.focused_field == Some(id) && id != "command",
                |d| focus_ring(d.bg(if p.dark { p.field_fill() } else { p.bg }), p),
            )
            .when(id == "command", |d| d.border_0().rounded_none())
            .when(matches!(id, "query" | "command"), |d| {
                d.child(glyph(Icon::Search, 16., p.quiet))
            })
            .focus_target()
            .child(div().flex_1().min_w_0().child(field))
    }
    pub(super) fn restore(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.draft = self.cfg.clone();
        for (id, _, value) in values(&self.cfg) {
            self.put(id, value, w, cx);
        }
        for id in ["stt-secret", "cleanup-secret"] {
            self.put(id, "", w, cx);
        }
        self.expanded = None;
        self.shell.menu = None;
        self.dirty = false;
        self.feedback.saved();
        self.end_test();
        self.apply_theme(w, cx);
    }
    pub(super) fn draft_values(&self, cx: &App) -> Result<Config> {
        let mut next = self.draft.clone();
        let get = |id| self.value(id, cx).trim().to_owned();
        macro_rules! parse {
            ($id:literal,$label:literal) => {
                get($id)
                    .parse()
                    .context(concat!("Enter a number for ", $label, "."))?
            };
        }
        let a = &mut next.app;
        a.hotkey = get("hotkey")
            .split('+')
            .map(|s| s.trim().to_ascii_uppercase())
            .collect::<Vec<_>>()
            .join(" + ");
        a.max_recording_seconds = parse!("limit", "maximum recording length");
        a.minimum_recording_ms = parse!("minimum", "minimum recording length");
        a.retry_expiry_seconds = parse!("retry", "retry time");
        a.silence_dbfs = parse!("silence", "silence threshold");
        let s = &mut next.stt;
        s.local_threads = parse!("threads", "CPU threads");
        s.local_idle_seconds = parse!("idle", "idle time");
        s.local_timeout_seconds = parse!("local-timeout", "local timeout");
        s.timeout_seconds = parse!("timeout", "speech timeout");
        s.chunk_seconds = parse!("chunk", "chunk length");
        s.overlap_seconds = parse!("overlap", "chunk overlap");
        s.concurrency = parse!("concurrency", "parallel requests");
        s.language = get("language");
        s.base_url = get("stt-url");
        s.model = get("stt-model");
        s.key_env = get("stt-name");
        let c = &mut next.cleanup;
        c.base_url = get("cleanup-url");
        c.model = get("cleanup-model");
        c.key_env = get("cleanup-name");
        if online::consent_scope(c) != c.contributor_consent {
            c.contributor_consent.clear();
        }
        c.timeout_seconds = parse!("cleanup-timeout", "refinement timeout");
        next.desktop.retention_days = parse!("retention", "retention");
        next.desktop.stt_usd_per_hour = parse!("price", "hourly rate");
        next.validate()?;
        Ok(next)
    }
    pub(super) fn key_info(&mut self) {
        self.key_status = credentials::storage(
            &self.profile,
            [&self.cfg.stt.key_env, &self.cfg.cleanup.key_env],
        );
    }
    pub(super) fn remove_key(
        &mut self,
        cleanup: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.can_edit()?;
        let (name, secret) = if cleanup {
            ("cleanup-name", "cleanup-secret")
        } else {
            ("stt-name", "stt-secret")
        };
        let name = self.value(name, cx).trim().to_owned();
        let p = self.profile.clone();
        let removed = name.clone();
        self.busy = Some("Updating the provider key…");
        background(
            w,
            cx,
            move || credentials::delete(&p, &name),
            move |v, reply, w, cx| {
                v.busy = None;
                match reply {
                    Ok(()) => {
                        v.put(secret, "", w, cx);
                        v.key_info();
                        v.wizard.saved.retain(|(saved, _)| saved != &removed);
                        v.progress.invalidate_provider();

                        if let Err(e) = v.profile.save_progress(&v.progress, &v.cfg) {
                            v.error(e.to_string());
                            return;
                        }
                        v.info("Key removed.");
                    }
                    Err(e) => v.error(e.to_string()),
                }
            },
        );
        Ok(())
    }
}
