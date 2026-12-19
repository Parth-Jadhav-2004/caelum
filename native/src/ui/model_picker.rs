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

pub(super) fn languages(m: &Model) -> String {
    if m.languages.iter().any(|code| code == "*") {
        "99 languages".into()
    } else {
        let names = m
            .languages
            .iter()
            .map(|code| home::language(code))
            .collect::<Vec<_>>();
        if names.len() > 3 {
            format!(
                "{} languages, including {}",
                names.len(),
                names[..3].join(", ")
            )
        } else {
            names.join(", ")
        }
    }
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
        let (mut enabled, _) = self.visible_models(chosen);
        enabled.retain(|m| self.model_available(m).is_none());
        let Some(i) = enabled
            .iter()
            .position(|m| self.library.radios[&m.id].focus.is_focused(w))
        else {
            return false;
        };
        let target = enabled[(i + if forward { 1 } else { enabled.len() - 1 }) % enabled.len()];
        self.dispatch(Cmd::Model("choose", target.id.clone()), w, cx);
        let radio = &self.library.radios[&target.id];
        w.focus(&radio.focus, cx);
        scroll::reveal_focus(w, cx);
        cx.notify();
        true
    }
    pub(super) fn model_available(&self, m: &Model) -> Option<String> {
        if m.retired() {
            return Some("Retired. Choose a replacement model.".into());
        }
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
    fn visible_models(&self, selected: Option<&str>) -> (Vec<&'static Model>, usize) {
        let total = models::memory_mb().0;
        let installed = |m: &Model| self.library.installed.get(&m.id) == Some(&true);
        let partial = |m: &Model| self.library.partial.get(&m.id).is_some_and(|n| *n > 0);
        let check = |m: &Model| self.library.needs_check.contains(&m.id);
        let active = |m: &Model| self.library.active.as_ref().is_some_and(|a| a.id == m.id);
        let mut cards = models::catalog()
            .iter()
            .filter(|m| {
                !m.retired() || (self.progress.complete && (installed(m) || check(m) || partial(m)))
            })
            .collect::<Vec<_>>();
        if !self.progress.complete {
            let show = |m: &&Model| {
                (m.tier != "more" && m.min_mem_total_mb <= total)
                    || installed(m)
                    || check(m)
                    || selected == Some(m.id.as_str())
                    || active(m)
                    || self.library.queue.contains(&m.id)
                    || partial(m)
            };
            let hidden = cards.iter().filter(|m| !show(m)).count();
            if !self.library.expanded {
                cards.retain(show);
            }
            return (cards, hidden);
        }
        cards.sort_by_key(|m| {
            if m.id == self.cfg.stt.local_model {
                0
            } else if active(m) || self.library.errors.contains_key(&m.id) {
                1
            } else if selected == Some(m.id.as_str()) || self.library.queue.contains(&m.id) {
                2
            } else if installed(m) || check(m) || partial(m) {
                3
            } else if m.min_mem_total_mb > total {
                6
            } else if matches!(
                m.id.as_str(),
                "parakeet-v3" | "whisper-base" | "whisper-small" | "whisper-large-v3"
            ) {
                4
            } else {
                5
            }
        });
        const LIMIT: usize = 4;
        let hidden = cards.len().saturating_sub(LIMIT);
        if !self.library.expanded {
            cards.truncate(LIMIT);
        }
        (cards, hidden)
    }
    pub(super) fn models(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mut root = vstack()
            .gap(px(if self.progress.complete { 6. } else { 16. }))
            .flex_shrink_0();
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

        let recommended = models::recommend(&lang);
        if recommended.is_none() && !self.progress.complete {
            root = root.child(text(
                "No speech model is recommended for this language on this computer.",
                14.,
                p.quiet,
            ));
        }
        let (visible, hidden) = self.visible_models(chosen);
        let mut group = vstack()
            .id("model-list")
            .role(Role::RadioGroup)
            .aria_label("Speech model")
            .gap(px(8.));
        let columns = if self.progress.complete {
            self.model_layout()
        } else if self.shell.width >= 1280. {
            2
        } else {
            1
        };
        for chunk in visible.chunks(columns) {
            let mut row = hstack().items_stretch().gap(px(8.)).flex_shrink_0();
            for m in chunk {
                let recommendation = (!self.progress.complete
                    && recommended == Some(m.id.as_str()))
                .then(|| home::language(if lang.is_empty() { "en" } else { &lang }));
                row = row.child(
                    self.model_card(
                        m,
                        if self.progress.complete {
                            self.cfg.stt.engine == "local"
                                && self.cfg.stt.local_model == m.id
                                && self.library.installed.get(&m.id) == Some(&true)
                        } else {
                            chosen == Some(m.id.as_str())
                        },
                        recommendation,
                        cx,
                    )
                    .flex_1()
                    .min_w_0(),
                );
            }
            for _ in chunk.len()..columns {
                row = row.child(
                    div()
                        .flex_1()
                        .px(px(10.))
                        .border_1()
                        .border_color(transparent_black()),
                );
            }
            group = group.child(row);
        }
        root = root.child(group).when(!self.progress.complete, |d| {
            d.child(note(format!("Models use {storage}"), p))
        });
        if hidden > 0 {
            let label = if self.library.expanded {
                "Show fewer models".into()
            } else {
                format!("Show {hidden} more models")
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
            .when(!queued && !m.retired(), |d| {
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
        blocked: bool,
        surface: Hsla,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let id = &m.id;
        let controls = hstack().gap(px(4.)).items_center().relative().flex_wrap();
        let loading = self.library.loading.as_ref() == Some(id);

        if loading && !ready {
            return controls.child(note("Loading…", p).px(px(8.)));
        }
        if m.retired() && !ready {
            return controls;
        }
        if !ready {
            let label = format!("Download {} \u{b7} {}", m.label, bytes(m.download_bytes));
            let key = format!("download-{id}");
            let cmd = Cmd::Model("download", id.clone());
            let download = if blocked {
                button(p, cx, key, "", Tone::DisabledOutline(surface), cmd)
                    .aria_label(label)
                    .p_0()
                    .gap_0()
                    .child(glyph(Icon::Download, 16., p.quiet))
            } else {
                icon_button(p, cx, key, &label, Icon::Download, cmd)
                    .border_1()
                    .border_color(p.border)
                    .text_color(p.ink)
            };
            return controls.child(download.size(px(32.)));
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
        let in_use = (self.cfg.stt.engine == "local" || self.cfg.stt.fallback == "local")
            && self.cfg.stt.local_model == *id;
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
            .when(selectable, |d| d.cursor_pointer())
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
                    && (self.progress.complete
                        || chosen
                        || self.selected_model(&self.value("language", cx)).is_none()),
            ))
            .keyboard_focus(p.keyboard_cues, move |s| s.border_color(p.ring).border_2());
        if selectable {
            radio = radio.on_click(cx.listener(choose.clone()));
        }
        let label = text(m.label.clone(), 14., p.ink).font_weight(FontWeight::MEDIUM);
        let mut title = hstack().min_w_0().flex_wrap().gap_x(px(8.)).child(
            hstack()
                .min_w_0()
                .gap(px(6.))
                .child(model_preview::logo(&m.id, p))
                .child(label),
        );
        if let Some(name) = recommended {
            title = title.child(note(format!("Recommended for {name}"), p));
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
        let state = if installed && self.progress.complete && chosen {
            "Installed · Active"
        } else if installed && self.progress.complete && in_use {
            "Installed · Fallback"
        } else if installed && self.progress.complete && self.cfg.stt.local_model == *id {
            "Installed · Saved for Local"
        } else {
            status
        };
        let progress = self.model_progress(m);
        let surface = if chosen { p.panel } else { p.bg };
        let first = if self.progress.complete {
            let detail = if in_use && installed {
                format!("{state}. Switch models to delete.")
            } else {
                state.to_owned()
            };
            let mut row = hstack()
                .focus_target()
                .gap(px(6.))
                .min_h(px(32.))
                .child(
                    radio
                        .flex_1()
                        .min_w_0()
                        .rounded(px(5.))
                        .min_h(px(32.))
                        .child(title),
                )
                .child(self.preview_button(id, &m.label, Some(m), &detail, cx));
            if progress.is_none() {
                row = row.child(self.model_actions(m, installed, !selectable, surface, cx));
            }
            vstack().child(row)
        } else {
            radio = radio
                .size(px(16.))
                .mt(px(4.))
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(if chosen { p.primary } else { p.input })
                .justify_center()
                .bg(if p.dark { rgb(0x3b3b3b).into() } else { p.bg });
            if chosen {
                radio = radio.child(div().size(px(10.)).rounded_full().bg(p.primary));
            }
            let size = bytes(if installed {
                m.disk_bytes
            } else {
                m.download_bytes
            });
            let language = if m.languages.len() > 3 {
                format!("{} languages", m.languages.len())
            } else {
                languages(m)
            };
            let info = hstack()
                .focus_target()
                .gap(px(8.))
                .items_start()
                .min_w_0()
                .child(radio)
                .child(
                    vstack()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .child(title)
                        .child(note(format!("{language} / {size}"), p))
                        .child(note(state, p))
                        .id(SharedString::from(format!("model-info-{id}")))
                        .when(selectable, |d| {
                            d.cursor_pointer().on_click(cx.listener(choose))
                        }),
                );
            vstack().child(info)
        };
        let mut card = vstack()
            .rounded(px(10.))
            .px(px(10.))
            .py(px(if self.progress.complete { 7. } else { 12. }))
            .border_1()
            .border_color(if chosen { p.ink } else { p.border })
            .when(chosen, |d| d.bg(p.panel))
            .child(first);
        let can_recheck = needs_check && progress.is_none();
        if let Some(progress) = progress {
            card = card
                .child(self.transfer_controls(m, surface, cx).mt(px(6.)))
                .child(progress.mt(px(6.)));
        }
        if let Some(reason) = blocked {
            card = card.child(note(reason, p).mt(px(8.)));
        }
        if let Some(error) = self.library.errors.get(id) {
            card = card.child(text(error.clone(), 12., p.danger).mt(px(8.)));
        }
        card.when(can_recheck, |row| {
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
        })
    }
}
