use super::models_view::bytes;
use super::*;
use crate::models::Model;
use std::time::Instant;

const NANO: &str = "cohere-transcribe-2.0-nano";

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
        if names.len() > 3 && m.runtime != "tinyasr" {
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

pub(super) fn fraction(n: u64, total: u64) -> f32 {
    (n as f32 / total.max(1) as f32).min(1.)
}

impl Transfer {
    pub(super) fn width(&self, now: Instant) -> f32 {
        let t = (now.duration_since(self.updated).as_secs_f32() / 0.12).min(1.);
        self.from + (fraction(self.progress.received, self.progress.total) - self.from) * t
    }
}

fn progress_text(progress: &models::Download) -> String {
    let models::Download {
        status,
        received,
        total,
    } = *progress;
    if total == 0 || !matches!(status, "Downloading" | "Starting" | "Paused") {
        return transfer_label(status).into();
    }
    let percent = (fraction(received, total) * 100.).round();
    if status == "Paused" {
        return format!("Paused · {percent:.0}%");
    }
    format!(
        "{percent:.0}% · {} / {} MB",
        received.div_ceil(1_000_000),
        total.div_ceil(1_000_000)
    )
}

impl Workspace {
    pub(super) fn remember_card_order(&mut self, cx: &Context<Self>) {
        if self.progress.complete && self.library.card_order.is_empty() {
            let selected = self.selected_model(&self.value("language", cx));
            self.library.card_order = self
                .visible_models(selected.map(|m| m.id.as_str()))
                .0
                .into_iter()
                .map(|m| m.id.clone())
                .collect();
        }
    }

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
                !m.retired()
                    || self.library.failed_partial(m)
                    || (self.progress.complete && (installed(m) || check(m) || partial(m)))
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
                NANO | "parakeet-v3" | "whisper-base" | "whisper-small"
            ) {
                4
            } else {
                5
            }
        });
        // Preserve the visible slots until the user changes the list size.
        if !self.library.card_order.is_empty() {
            cards.sort_by_key(|m| {
                self.library
                    .card_order
                    .iter()
                    .position(|id| *id == m.id)
                    .unwrap_or(usize::MAX)
            });
        }
        const LIMIT: usize = 4;
        let hidden = cards.len().saturating_sub(LIMIT);
        if !self.library.expanded {
            cards.truncate(LIMIT);
        }
        (cards, hidden)
    }
    pub(super) fn models(&self, window: &Window, cx: &Context<Self>) -> Div {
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
                if models::memory_mb().1 < 2048 && matches!(lang.as_str(), "" | "en") {
                    "Available memory is low. Close other apps to free memory for a local model."
                } else {
                    "No default model for this language. Check language support before downloading."
                },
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
            let mut row = hstack().items_start().gap(px(8.)).flex_shrink_0();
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
                        window,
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
        root
    }
}

impl Library {
    pub(super) fn failed_partial(&self, m: &Model) -> bool {
        self.errors.contains_key(&m.id)
            && self.installed.get(&m.id) != Some(&true)
            && self.partial.get(&m.id).is_some_and(|bytes| *bytes > 0)
    }

    pub(super) fn model_progress(&self, m: &Model) -> Option<models::Download> {
        // A concurrent scan may see the receipt before the transfer finishes.
        if let Some(a) = self.active.as_ref().filter(|a| a.id == m.id) {
            return (!a.cancel).then(|| a.progress.clone());
        }
        let received = self.partial.get(&m.id).copied().unwrap_or_default();
        let queued = self.queue.contains(&m.id);
        if !queued && (self.errors.contains_key(&m.id) || self.installed.get(&m.id) == Some(&true))
        {
            return None;
        }
        (queued || received > 0 || self.paused.contains(&m.id)).then_some(models::Download {
            status: if queued { "Queued" } else { "Paused" },
            received,
            total: m.download_bytes,
        })
    }
}

impl Workspace {
    fn model_fill(
        &self,
        m: &Model,
        progress: Option<&models::Download>,
        window: &Window,
    ) -> Option<Div> {
        let now = Instant::now();
        let mut left = 0.;
        let mut opacity = 1.;
        let width = if let Some(progress) = progress {
            if let Some(a) = self.library.active.as_ref().filter(|a| a.id == m.id) {
                if progress.total == 0 {
                    window.request_animation_frame();
                    left = (now.duration_since(a.updated).as_secs_f32() / 1.4).fract() * 1.3 - 0.3;
                    0.3
                } else {
                    if now.duration_since(a.updated) < Duration::from_millis(120) {
                        window.request_animation_frame();
                    }
                    a.width(now)
                }
            } else {
                opacity = 0.6;
                fraction(progress.received, progress.total)
            }
        } else {
            let done = self.library.completed.get(&m.id)?;
            if self.library.installed.get(&m.id) != Some(&true)
                || self.library.errors.contains_key(&m.id)
            {
                return None;
            }
            opacity = 1. - now.duration_since(*done).as_secs_f32() / 0.4;
            if opacity <= 0. {
                return None;
            }
            window.request_animation_frame();
            1.
        };
        if width <= 0. {
            return None;
        }
        let p = self.p;
        let (fill, edge) = if self.cfg.app.high_contrast {
            (p.ink.opacity(0.25), p.ink)
        } else {
            (p.primary.opacity(0.09), p.primary.opacity(0.45))
        };
        // A plain, non-interactive div paints behind the controls without a hitbox.
        Some(
            div()
                .absolute()
                .left(relative(left))
                .top_0()
                .bottom_0()
                .w(relative(width))
                .bg(fill)
                .border_r_1()
                .border_color(edge)
                .opacity(opacity),
        )
    }

    fn transfer_controls(&self, m: &Model, cx: &Context<Self>) -> Div {
        let btn = |verb, label, icon, size| {
            icon_button(
                self.p,
                cx,
                format!("{verb}-{}", m.id),
                &format!("{label} {}", m.label),
                icon,
                Cmd::Model(verb, m.id.clone()),
            )
            .size(px(size))
        };
        hstack()
            .flex_shrink_0()
            .when(
                !self.library.queue.contains(&m.id)
                    && !m.retired()
                    && !self.library.failed_partial(m),
                |d| {
                    d.child(
                        if self.library.active.as_ref().is_some_and(|a| a.id == m.id) {
                            btn("pause", "Pause", Icon::Pause, 32.)
                        } else {
                            btn("download", "Resume", Icon::Play, 32.)
                        },
                    )
                },
            )
            .child(btn("cancel", "Cancel", Icon::X, 28.))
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
        let controls = hstack()
            .gap(px(4.))
            .items_center()
            .relative()
            .flex_shrink_0();
        let loading = self.library.loading.as_ref() == Some(id);

        if loading {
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
    pub(super) fn model_card(
        &self,
        m: &Model,
        chosen: bool,
        recommended: Option<&str>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let id = &m.id;
        let installed = self.library.installed.get(id) == Some(&true);
        let needs_check = self.library.needs_check.contains(id);
        let in_use = self.model_in_use(id);
        let blocked = self.model_available(m);
        let selectable = blocked.is_none() && self.library.loading.is_none();
        let model = id.clone();
        let choose = move |v: &mut Workspace,
                           _: &ClickEvent,
                           w: &mut Window,
                           cx: &mut Context<Workspace>| {
            v.dispatch(Cmd::Model("choose", model.clone()), w, cx)
        };
        let progress = self.library.model_progress(m);
        let error = self.library.errors.get(id);
        let featured = self.progress.complete
            && id == NANO
            && blocked.is_none()
            && progress.is_none()
            && error.is_none()
            && !needs_check;
        let mut radio = hstack()
            .when(selectable, |d| d.cursor_pointer())
            .id(SharedString::from(format!("model-radio-{id}")))
            .role(Role::RadioButton)
            .aria_label(if featured {
                format!("{}, Recommended", m.label)
            } else {
                m.label.clone()
            })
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
            radio = radio.on_click(cx.listener(choose));
        }
        let failed_partial = self.library.failed_partial(m);
        let detail = if let Some(error) = error {
            error.clone()
        } else if let Some(progress) = &progress {
            progress_text(progress)
        } else {
            blocked.clone().unwrap_or_else(|| bytes(m.download_bytes))
        };
        let mut status = text(
            detail.clone(),
            12.,
            if error.is_some() { p.danger } else { p.quiet },
        )
        .truncate()
        .id(SharedString::from(format!("progress-{id}")));
        if let Some(progress) = &progress {
            status = status
                .flex_shrink_0()
                .role(Role::ProgressIndicator)
                .aria_label(format!("{} download", m.label))
                .aria_value(detail);
            if progress.total > 0
                && matches!(progress.status, "Downloading" | "Paused" | "Starting")
            {
                status = status
                    .aria_min_numeric_value(0.)
                    .aria_max_numeric_value(100.)
                    .aria_numeric_value(f64::from(
                        fraction(progress.received, progress.total) * 100.,
                    ));
            }
        }
        let name = text(m.label.clone(), 14., p.ink)
            .font_weight(FontWeight::MEDIUM)
            .truncate();
        let mut title = hstack()
            .min_w_0()
            .gap(px(6.))
            .child(model_preview::logo(id, p));
        title = if featured {
            let tag = text("Recommended", 11., p.ink)
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(15.))
                .px(px(5.))
                .rounded(px(4.))
                .bg(p.wash)
                .flex_shrink_0();
            title.child(
                vstack()
                    .child(name)
                    .child(hstack().gap(px(6.)).child(tag).child(status)),
            )
        } else {
            title.child(name).child(status)
        };
        if progress.is_none()
            && error.is_none()
            && let Some(name) = recommended
        {
            title = title.child(note(format!("Recommended for {name}"), p).truncate());
        }
        let status = if let Some(progress) = &progress {
            transfer_label(progress.status)
        } else if installed {
            "Installed"
        } else if needs_check {
            "Files need checking"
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
        let surface = if chosen { p.panel } else { p.bg };
        let preview = if let Some(error) = error {
            error.clone()
        } else if in_use && installed {
            format!("{state}. Switch models to delete.")
        } else if !installed && self.library.pending.as_ref() == Some(id) {
            format!(
                "{state}. Caelum will switch to {} when it’s downloaded.",
                m.label
            )
        } else {
            state.to_owned()
        };
        let mut row = hstack()
            .relative()
            .size_full()
            .focus_target()
            .gap(px(4.))
            .px(px(10.))
            .child(
                radio
                    .flex_1()
                    .min_w_0()
                    .rounded(px(5.))
                    .h(px(32.))
                    .child(title),
            )
            .child(self.preview_button(id, &m.label, Some(m), &preview, cx));
        if progress.is_none() && !self.library.transferring(id) {
            if needs_check && self.library.loading.as_ref() != Some(id) {
                row = row.child(
                    button(
                        p,
                        cx,
                        format!("verify-{id}"),
                        "Check files",
                        Tone::NeutralOn(surface),
                        Cmd::Model("verify", id.clone()),
                    )
                    .aria_label(format!("Check files for {}", m.label))
                    .px(px(6.))
                    .h(px(32.)),
                );
            }
            if self.progress.complete || (failed_partial && self.wizard.step > 2) {
                row = row.child(self.model_actions(m, installed, !selectable, surface, cx));
            }
        }
        if progress.is_some() || failed_partial {
            row = row.child(self.transfer_controls(m, cx));
        }
        div()
            .relative()
            .h(px(48.))
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(if chosen { p.ink } else { p.border })
            .bg(surface)
            .children(self.model_fill(m, progress.as_ref(), window))
            .child(row)
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, AtomicBool, Duration, Instant, Transfer, models, progress_text};

    #[test]
    fn tinyasr_previews_name_every_language_in_the_pack() {
        let pack = models::find("tinyasr-gu-bn-pa-si-or-as").unwrap();
        assert_eq!(
            super::languages(pack),
            "Gujarati, Bengali, Punjabi, Sinhala, Odia, Assamese"
        );
    }

    #[test]
    fn failed_partial_allows_discard_without_reporting_progress() {
        let mut library = super::Library::default();
        for id in ["parakeet-v3", "whisper-turbo"] {
            let m = models::find(id).unwrap();
            library.errors.insert(id.into(), "Disk full".into());
            library.partial.insert(id.into(), 0);
            assert!(!library.failed_partial(m));
            assert!(library.model_progress(m).is_none());
            library.partial.insert(id.into(), 123);
            assert!(library.failed_partial(m));
            assert!(library.model_progress(m).is_none());
            assert_eq!(library.errors[id], "Disk full");
            library.errors.remove(id);
            assert!(!library.failed_partial(m));
            assert_eq!(library.model_progress(m).unwrap().status, "Paused");
        }
    }

    #[test]
    fn inline_transfer_status_uses_one_unit_and_handles_unknown_totals() {
        let mut progress = models::Download {
            status: "Downloading",
            received: 157_000_000,
            total: 671_000_000,
        };
        assert_eq!(progress_text(&progress), "23% · 157 / 671 MB");
        progress.status = "Paused";
        assert_eq!(progress_text(&progress), "Paused · 23%");
        progress.status = "Downloading";
        progress.total = 0;
        assert_eq!(progress_text(&progress), "Downloading");
    }

    #[test]
    fn fill_advances_linearly_and_clamps_at_the_card_edge() {
        let updated = Instant::now();
        let transfer = Transfer {
            id: "test".into(),
            stop: Arc::new(AtomicBool::new(false)),
            cancel: false,
            from: 0.5,
            updated,
            progress: models::Download {
                status: "Downloading",
                received: 101,
                total: 100,
            },
        };
        assert_eq!(transfer.width(updated), 0.5);
        assert_eq!(transfer.width(updated + Duration::from_millis(60)), 0.75);
        assert_eq!(transfer.width(updated + Duration::from_millis(120)), 1.);
        assert_eq!(transfer.width(updated + Duration::from_secs(1)), 1.);
    }
}
