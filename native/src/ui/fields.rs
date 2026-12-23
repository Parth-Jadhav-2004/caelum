use super::*;

// GPUI Component exposes selection fill but one foreground for the entire
// input. A fully selected value can invert both. For a partial selection,
// retain the field ink and use the same translucent primary as other text.
#[derive(IntoElement)]
struct Editable {
    state: Entity<InputState>,
    label: &'static str,
    id: &'static str,
    disabled: bool,
    palette: Palette,
}
impl RenderOnce for Editable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let state = self.state.read(cx);
        let focused = window.is_window_active() && state.focus_handle(cx).is_focused(window);
        let invert = focused
            && !state.selected_range().is_empty()
            && state.selected_range() == (0..state.text().len());
        let field = RenderOnce::render(
            Input::new(&self.state)
                .aria_label(self.label)
                .appearance(false)
                .focus_bordered(false)
                .px_0()
                .text_size(px(15.))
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
        let id = self.id;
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
            .when(id == "command", |d| d.border_0().rounded_none())
            .when(matches!(id, "query" | "command"), |d| {
                d.child(glyph(Icon::Search, 16., p.quiet))
            })
            .when(focused && p.keyboard_cues, |d| {
                // GPUI paints the shadow behind the entire field, including its center.
                d.bg(if p.dark { p.field_fill() } else { p.bg })
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(0.), p.ring).spread_radius(px(3.)),
                    ])
            })
            .child(div().flex_1().min_w_0().child(field))
    }
}

// Keep existing credential aliases on upgrades. New custom endpoints have
// independent, deterministic slots, including different paths on one host.
fn provider_key(url: &str, saved_url: &str, saved_name: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if !saved_name.is_empty() && url == saved_url.trim_end_matches('/') {
        return saved_name.to_owned();
    }
    match url {
        online::GROQ => "GROQ_API_KEY".into(),
        online::OPENROUTER => "OPENROUTER_API_KEY".into(),
        online::OPENAI => "OPENAI_API_KEY".into(),
        _ => format!(
            "CAELUM_{}",
            models::sha256_bytes(url.as_bytes()).to_ascii_uppercase()
        ),
    }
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
        ("cleanup-url", "Refinement API base URL", c.base_url.clone()),
        (
            "cleanup-model",
            "Leave blank to turn refinement off",
            c.model.clone(),
        ),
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
    pub(super) fn make_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for id in ["correction", "spelling", "practice"] {
            let field = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .rows(2)
                    .placeholder(if id == "practice" {
                        "Your words will appear here"
                    } else {
                        ""
                    })
            });
            cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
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
                    .px(px(8.))
                    .py(px(8.))
                    .child(field),
            )
    }
    pub(super) fn input(&self, id: &'static str, label: &'static str) -> Div {
        let p = self.p;
        let field = Editable {
            id,
            state: self.fields[id].clone(),
            label,
            disabled: self.busy.is_some() && id != "query",
            palette: p,
        };
        div()
            .w_full()
            .min_w_0()
            .h(px(36.))
            .focus_target()
            .child(field)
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
    pub(super) fn provider_keys(&self, cx: &App) -> (String, String) {
        let url = self.value("stt-url", cx);
        let cleanup = self.value("cleanup-url", cx);
        let speech = provider_key(&url, &self.cfg.stt.base_url, &self.cfg.stt.key_env);
        let refinement = if cleanup.trim().is_empty() {
            speech.clone()
        } else {
            provider_key(
                &cleanup,
                &self.cfg.cleanup.base_url,
                &self.cfg.cleanup.key_env,
            )
        };
        (speech, refinement)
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
        let c = &mut next.cleanup;
        c.base_url = get("cleanup-url");
        c.model = get("cleanup-model");
        (s.key_env, c.key_env) = self.provider_keys(cx);
        if c.base_url.is_empty() {
            c.base_url.clone_from(&s.base_url);
        }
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
        self.key_status = credentials::storage_for(
            &self.profile,
            [
                (&self.cfg.stt.key_env, &self.cfg.stt.base_url),
                (&self.cfg.cleanup.key_env, &self.cfg.cleanup.base_url),
            ],
        );
    }
    pub(super) fn remove_key(
        &mut self,
        cleanup: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.can_edit()?;
        let (speech, refinement) = self.provider_keys(cx);
        let (name, secret) = if cleanup {
            (refinement, "cleanup-secret")
        } else {
            (speech, "stt-secret")
        };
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

#[cfg(test)]
mod tests {
    use super::{credentials, online, provider_key};

    #[test]
    fn endpoint_keys_are_stable_and_keep_legacy_credentials() {
        let key = |url| provider_key(url, online::GROQ, "GROQ_API_KEY");
        let custom = key("https://example.org/a/v1");
        assert!(credentials::valid_name(&custom));
        assert_eq!(custom, key("https://example.org/a/v1/"));
        assert_ne!(custom, key("https://example.org/b/v1"));
        assert_eq!(key(online::OPENROUTER), "OPENROUTER_API_KEY");
        assert_eq!(
            provider_key(
                "https://example.org/v1/",
                "https://example.org/v1",
                "LEGACY_KEY"
            ),
            "LEGACY_KEY"
        );
    }
}
