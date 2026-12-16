use super::models_view::bytes;
use super::*;
use crate::models::Model;

pub(super) struct Radio {
    pub(super) focus: FocusHandle,
    pub(super) trigger: model_menu::Trigger,
}
impl Radio {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle(),
            trigger: model_menu::Trigger::new(cx),
        }
    }
}

fn languages(m: &Model, all: bool) -> String {
    let mut result = if m.languages.iter().any(|code| code == "*") {
        "99 languages".into()
    } else {
        let names = m
            .languages
            .iter()
            .map(|code| home::language(code))
            .collect::<Vec<_>>();
        if !all && names.len() > 3 {
            format!(
                "{} languages, including {}",
                names.len(),
                names[..3].join(", ")
            )
        } else {
            names.join(", ")
        }
    };
    if all && m.auto_language {
        result.push_str(" · Detects the language automatically");
    }
    result
}

fn transfer_label(status: &str) -> &str {
    match status {
        "Verifying" => "Verifying files",
        _ => status,
    }
}

impl Workspace {
    pub(super) fn move_model_focus(
        &mut self,
        forward: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.library.radios.values().any(|r| r.focus.is_focused(w)) {
            return false;
        }
        let chosen = self
            .selected_model(&self.value("language", cx))
            .map(|m| m.id.as_str());
        let total = models::memory_mb().0;
        let enabled = models::catalog()
            .iter()
            .filter(|m| {
                (self.library.expanded || self.is_visible(m, chosen, total))
                    && self.model_available(m).is_none()
            })
            .collect::<Vec<_>>();
        let Some(i) = enabled
            .iter()
            .position(|m| self.library.radios[&m.id].focus.is_focused(w))
        else {
            return false;
        };
        let target = enabled[(i + if forward { 1 } else { enabled.len() - 1 }) % enabled.len()];
        self.library.selected = Some(target.id.clone());
        let radio = &self.library.radios[&target.id];
        w.focus(&radio.focus, cx);
        scroll::reveal_focus(w, cx);
        cx.notify();
        true
    }
    pub(super) fn model_available(&self, m: &Model) -> Option<String> {
        if self.library.installed.get(&m.id) == Some(&true) {
            return None;
        }
        if models::memory_mb().0 < m.min_mem_total_mb {
            return Some(format!(
                "Needs {} GB memory",
                m.min_mem_total_mb.div_ceil(1024)
            ));
        }
        let needed = (m.min_disk_free_mb * 1_000_000).max(m.download_bytes * 11 / 10 + 200_000_000);
        let space = self.library.available;
        if space > 0 && space < needed {
            return Some(format!(
                "Needs {} free. You have {}.",
                bytes(needed),
                bytes(space)
            ));
        }
        None
    }
    fn is_visible(&self, m: &Model, selected: Option<&str>, total: u64) -> bool {
        m.tier != "more" && m.min_mem_total_mb <= total
            || self.library.installed.get(&m.id) == Some(&true)
            || self.library.needs_check.contains(&m.id)
            || selected == Some(m.id.as_str())
            || self.library.active.as_ref().is_some_and(|a| a.id == m.id)
            || self.library.queue.contains(&m.id)
            || self.library.partial.get(&m.id).is_some_and(|n| *n > 0)
    }
    pub(super) fn models(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut root = vstack().gap(px(16.)).flex_shrink_0();
        if !models::supported() {
            return root.child(
                text(
                    "Local recognition is unavailable on this processor.",
                    14.,
                    p.quiet,
                )
                .py(px(16.)),
            );
        }
        let lang = self.value("language", cx);
        let chosen = self.selected_model(&lang).map(|m| m.id.as_str());
        let storage = bytes(self.library.storage_bytes);
        root = root.child(note(format!("Models use {storage}"), p).pt(px(16.)));
        let recommended = models::recommend(&lang);
        if recommended.is_none() {
            root = root.child(text(
                "No speech model is recommended for this language on this computer.",
                14.,
                p.quiet,
            ));
        }
        let total = models::memory_mb().0;
        let hidden = models::catalog()
            .iter()
            .filter(|m| !self.is_visible(m, chosen, total))
            .count();
        let visible = models::catalog()
            .iter()
            .filter(|m| self.library.expanded || self.is_visible(m, chosen, total))
            .collect::<Vec<_>>();
        let mut group = vstack()
            .id("model-list")
            .role(Role::RadioGroup)
            .aria_label("Speech model")
            .gap(px(12.));
        let columns = if !self.progress.complete && self.shell.width >= 1280. {
            2
        } else {
            1
        };
        for chunk in visible.chunks(columns) {
            let mut row = hstack().items_start().gap(px(12.)).flex_shrink_0();
            for m in chunk {
                let recommendation = (recommended == Some(m.id.as_str()))
                    .then(|| home::language(if lang.is_empty() { "en" } else { &lang }));
                row = row.child(vstack().flex_1().child(self.model_card(
                    m,
                    chosen == Some(m.id.as_str()),
                    recommendation,
                    cx,
                )));
            }
            if chunk.len() < columns {
                row = row.child(space());
            }
            group = group.child(row);
        }
        root = root.child(group);
        if hidden > 0 {
            let label = if self.library.expanded {
                "Show fewer models".into()
            } else {
                format!("Show all models ({hidden})")
            };
            root = root.child(
                hstack().child(
                    button(
                        p,
                        cx,
                        "more-models",
                        label,
                        Tone::Quiet,
                        Cmd::Model("all", models::catalog()[0].id.clone()),
                    )
                    .h(px(32.))
                    .px(px(12.)),
                ),
            );
        }
        if let Some(m) = self.library.pending.as_deref().and_then(models::find)
            && self.library.installed.get(&m.id) != Some(&true)
        {
            root = root.child(
                note(
                    format!("Caelum will switch to {} when it’s downloaded.", m.label),
                    p,
                )
                .id("pending-model")
                .role(Role::Status),
            );
        }
        root
    }
    fn model_notes(&self, m: &Model, cx: &Context<Self>) -> Div {
        let p = self.p;
        let full = |s: String| note(s, p).line_height(px(24.));
        let field = |label: &str, value: String| {
            let medium = HighlightStyle {
                font_weight: Some(FontWeight::MEDIUM),
                ..Default::default()
            };
            div()
                .min_w_0()
                .text_size(px(12.))
                .line_height(px(24.))
                .text_color(p.quiet)
                .child(
                    StyledText::new(format!("{label} {value}"))
                        .with_highlights([(0..label.len(), medium)]),
                )
        };
        let memory = if m.min_ram_available_mb >= 1024 {
            format!("{} GiB", m.min_ram_available_mb as f64 / 1024.)
        } else {
            format!("{} MiB", m.min_ram_available_mb)
        };
        let timing = if m.reference_wait_ms.is_some() {
            "Reference timing uses 7–17 second English clips on an Intel i5-13450HX CPU."
        } else {
            "This model has no reference timing yet."
        };
        let url = m.licence.url.clone();
        let directory = m.path(&self.profile).display().to_string();
        let key = format!("model-path-{}", m.id);
        vstack()
            .pt(px(8.))
            .gap(px(4.))
            .child(field("Languages:", languages(m, true)))
            .child(field(
                "Timing:",
                format!("{timing} Your wait varies with hardware and recording length."),
            ))
            .when(m.min_ram_available_mb > 0, |d| {
                d.child(field(
                    "Memory:",
                    format!("Needs at least {memory} free to load"),
                ))
            })
            .child(
                hstack()
                    .focus_target()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(full("Licence:".into()).font_weight(FontWeight::MEDIUM))
                    .child(
                        full(m.licence.attribution.clone())
                            .id(SharedString::from(format!("licence-{}", m.id)))
                            .underline()
                            .tab_index(0)
                            .role(Role::Link)
                            .rounded(px(4.))
                            .link_focus(p)
                            .aria_label(m.licence.attribution.clone())
                            .cursor_pointer()
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    ),
            )
            .child(
                hstack()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(full("Stored in:".into()).font_weight(FontWeight::MEDIUM))
                    .child(full(directory.clone()))
                    .child(self.copy_button(key, directory, cx)),
            )
    }
    pub(super) fn model_progress(&self, m: &Model) -> Option<Div> {
        let p = self.p;
        let a = self.library.active.as_ref().filter(|a| a.id == m.id);
        let partial = self.library.partial.get(&m.id).copied().unwrap_or(0);
        if a.is_none() && partial == 0 && !self.library.queue.contains(&m.id) {
            return None;
        }
        let (status, n, total) = a.map_or_else(
            || {
                (
                    if self.library.queue.contains(&m.id) {
                        "Queued"
                    } else {
                        "Paused"
                    },
                    partial,
                    m.download_bytes,
                )
            },
            |a| (a.progress.status, a.progress.received, a.progress.total),
        );
        let total = if total == 0 { m.download_bytes } else { total };
        let fraction = (n as f32 / total.max(1) as f32).min(1.);
        let percent = (fraction * 100.).round();
        let detail = format!(
            "{} · {percent:.0}% · {} / {}",
            transfer_label(status),
            bytes(n),
            bytes(total),
        );
        // The byte count describes the download. File checks and installation
        // have no separate numeric progress measurement.
        let checking = matches!(status, "Verifying" | "Installing" | "Unpacking");
        let bar = div()
            .id(SharedString::from(format!("progress-{}", m.id)))
            .role(Role::ProgressIndicator)
            .aria_label(format!("{} download", m.label))
            .aria_value(detail.clone())
            .when(!checking, |d| {
                d.aria_min_numeric_value(0.)
                    .aria_max_numeric_value(100.)
                    .aria_numeric_value(f64::from(percent))
            })
            .h(px(8.))
            .bg(if checking {
                p.hover
            } else {
                p.primary.opacity(0.2)
            })
            .rounded_full()
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(if checking { p.quiet } else { p.primary })
                    .w(relative(if checking { 1. / 3. } else { fraction })),
            );
        Some(vstack().gap(px(8.)).child(bar).child(note(detail, p)))
    }
    pub(super) fn transfer_controls(&self, m: &Model, surface: Hsla, cx: &Context<Self>) -> Div {
        let p = self.p;
        let active = self.library.active.as_ref().filter(|a| a.id == m.id);
        let queued = self.library.queue.contains(&m.id);
        let btn = |verb, label| {
            button(
                p,
                cx,
                format!("{verb}-{}", m.id),
                label,
                if verb == "cancel" {
                    Tone::Quiet
                } else {
                    Tone::NeutralOn(surface)
                },
                Cmd::Model(verb, m.id.clone()),
            )
            .px(px(12.))
            .h(px(32.))
        };
        hstack()
            .gap(px(4.))
            .flex_wrap()
            .when(!queued, |d| {
                d.child(if active.is_some() {
                    btn("pause", "Pause")
                } else {
                    btn("download", "Resume")
                })
            })
            .child(btn("cancel", "Cancel"))
    }
    fn model_actions(
        &self,
        m: &Model,
        ready: bool,
        in_use: bool,
        blocked: bool,
        surface: Hsla,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let id = &m.id;
        let mut controls = hstack().gap(px(4.)).items_center().relative().flex_wrap();
        let command = |op| Cmd::Model(op, id.clone());
        let btn = |op, label| {
            button(
                p,
                cx,
                format!("{op}-{id}"),
                label,
                if blocked {
                    Tone::DisabledOutline(surface)
                } else {
                    Tone::NeutralOn(surface)
                },
                command(op),
            )
            .h(px(32.))
            .px(px(12.))
        };
        let loading = self.library.loading.as_ref() == Some(id);
        if !self.progress.complete {
            return controls;
        }
        if loading && !ready {
            return controls.child(note("Loading…", p).px(px(8.)));
        }
        if !ready {
            return controls.child(
                btn(
                    "download",
                    if self.library.errors.contains_key(id) {
                        "Download again"
                    } else {
                        "Download"
                    },
                )
                .aria_label(format!("Download {}", m.label)),
            );
        }
        if loading || in_use {
            let status = if loading {
                "Loading…"
            } else if self.engine.local.loaded().is_some_and(|s| s.id == *id) {
                "Ready · in use"
            } else {
                "Resting · loads when needed"
            };
            controls = controls.child(note(status, p).px(px(8.)));
        } else {
            controls = controls.child(btn("use", "Use"));
        }
        controls.child(self.model_menu(m, cx))
    }
    fn model_card(
        &self,
        m: &Model,
        chosen: bool,
        recommended: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let id = &m.id;
        let installed = self.library.installed.get(id) == Some(&true);
        let needs_check = self.library.needs_check.contains(id);
        let in_use = self.cfg.stt.engine == "local" && self.cfg.stt.local_model == *id;
        let blocked = self.model_available(m);
        let selectable = blocked.is_none() && self.library.loading.is_none();
        let model = id.clone();
        let choose = move |v: &mut Workspace,
                           _: &ClickEvent,
                           w: &mut Window,
                           cx: &mut Context<Workspace>| {
            v.dispatch(Cmd::Model("choose", model.clone()), w, cx)
        };
        let mut radio = hstack()
            .id(SharedString::from(format!("model-radio-{id}")))
            .role(Role::RadioButton)
            .aria_label(m.label.clone())
            .aria_toggled(if chosen {
                Toggled::True
            } else {
                Toggled::False
            })
            .track_focus(&self.library.radios[id].focus.clone().tab_stop(
                selectable
                    && (chosen
                        || self.library.selected.is_none()
                            && self.draft.stt.local_model.is_empty()),
            ))
            .size(px(16.))
            .mt(px(4.))
            .flex_shrink_0()
            .rounded_full()
            .border_1()
            .border_color(if chosen { p.primary } else { p.input })
            .justify_center()
            .bg(if p.dark { rgb(0x3b3b3b).into() } else { p.bg })
            .keyboard_focus(p.keyboard_cues, move |s| s.border_color(p.ring).border_2());
        if chosen {
            radio = radio.child(div().size(px(10.)).rounded_full().bg(p.primary));
        }
        if selectable {
            radio = radio.cursor_pointer().on_click(cx.listener(choose.clone()));
        }
        let label = text(m.label.clone(), 14., p.ink)
            .font_weight(FontWeight::MEDIUM)
            .id(SharedString::from(format!("model-label-{id}")))
            .when(selectable, |d| {
                d.cursor_pointer().on_click(cx.listener(choose))
            });
        let mut title = hstack()
            .items_baseline()
            .flex_wrap()
            .gap_x(px(8.))
            .child(label);
        if let Some(name) = recommended {
            title = title.child(note(format!("Recommended for {name}"), p));
        }
        let loaded = self
            .engine
            .local
            .loaded()
            .filter(|s| s.id == *id && s.decode_ms > 0.);
        let decode = loaded
            .map(|s| s.decode_ms)
            .or_else(|| self.library.decode.get(id).copied());
        let timing = if let Some(ms) = decode {
            format!("{:.1} s last time", ms / 1000.)
        } else if let Some(ms) = m.reference_wait_ms {
            format!("about {:.1} s on a reference CPU", ms as f64 / 1000.)
        } else {
            "Measured after your first dictation".into()
        };
        let mut copy = vstack()
            .gap(px(4.))
            .child(note(format!("Wait when you stop: {timing}"), p));
        if let Some(wer) = m.wer.open_asr_latest.or(m.wer.open_asr_v1_1) {
            copy = copy.child(note(
                format!(
                    "About 1 in {:.0} words wrong (English tests)",
                    (100. / wer).round().max(1.)
                ),
                p,
            ));
        }
        let status = if let Some(a) = self.library.active.as_ref().filter(|a| a.id == *id) {
            transfer_label(a.progress.status)
        } else if self.library.queue.contains(id) {
            "Queued"
        } else if self.library.partial.get(id).is_some_and(|n| *n > 0) {
            "Paused"
        } else if installed {
            "Installed"
        } else if needs_check {
            "Files need checking"
        } else if self.library.errors.contains_key(id) {
            "Download failed"
        } else {
            "Not installed"
        };
        copy = copy
            .child(note(format!("Languages: {}", languages(m, false)), p))
            .child(note(format!("Download: {}", bytes(m.download_bytes)), p))
            .child(note(status, p));
        let info = hstack()
            .focus_target()
            .gap(px(12.))
            .items_start()
            .min_w_0()
            .flex_1()
            .child(radio)
            .child(vstack().flex_1().gap(px(1.)).child(title).child(copy));
        let progress = self.model_progress(m);
        let surface = if chosen { p.panel } else { p.bg };
        let actions = if progress.is_some() {
            self.transfer_controls(m, surface, cx)
        } else {
            self.model_actions(m, installed, in_use, !selectable, surface, cx)
        };
        let first = hstack()
            .items_start()
            .flex_wrap()
            .gap(px(12.))
            .child(info)
            .child(actions);
        let mut card = vstack()
            .rounded(px(10.))
            .p(px(16.))
            .border_1()
            .border_color(if chosen { p.ink } else { p.border })
            .when(chosen, |d| d.bg(p.panel))
            .child(first);
        let can_recheck = needs_check && progress.is_none();
        if let Some(progress) = progress {
            card = card.child(progress.mt(px(16.)));
        }
        if let Some(reason) = blocked {
            card = card.child(note(reason, p).mt(px(8.)));
        }
        if let Some(error) = self.library.errors.get(id) {
            card = card.child(text(error.clone(), 12., p.danger).mt(px(8.)));
        }
        let open = self.library.detail.as_ref() == Some(id);
        let detail = button(
            p,
            cx,
            format!("model-details-{id}"),
            "Details",
            Tone::Quiet,
            Cmd::Model("details", id.clone()),
        )
        .aria_expanded(open)
        .mt(px(12.))
        .h(px(32.))
        .px_0()
        .gap(px(4.))
        .text_size(px(12.))
        .font_weight(FontWeight::NORMAL)
        .text_color(p.quiet)
        .child(glyph(Icon::ChevronDown, 12., p.quiet));
        let tools = hstack()
            .gap(px(16.))
            .child(detail)
            .when(can_recheck, |row| {
                row.child(
                    button(
                        p,
                        cx,
                        format!("verify-{id}"),
                        "Check files",
                        Tone::NeutralOn(surface),
                        Cmd::Model("verify", id.clone()),
                    )
                    .aria_label(format!("Check files for {}", m.label))
                    .mt(px(12.))
                    .h(px(32.)),
                )
            });
        card.child(tools)
            .when(open, |d| d.child(self.model_notes(m, cx)))
    }
}
