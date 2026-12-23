use super::*;
use icons::{Symbol, symbol};

pub(super) fn logo(id: &str, p: Palette) -> Canvas<()> {
    let mark = match id {
        "parakeet-v2" | "parakeet-v3" | "parakeet-110m" | "canary-180m" => {
            Symbol::Brand(include_bytes!("../../assets/brands/nvidia.svg"))
        }
        "distil-large-v3.5" => Symbol::Brand(include_bytes!("../../assets/brands/huggingface.svg")),
        id if id.starts_with("cohere-") => {
            Symbol::Brand(include_bytes!("../../assets/brands/cohere.svg"))
        }
        "whisper-base"
        | "whisper-small"
        | "whisper-large-v3"
        | "whisper-large-v3-turbo"
        | "whisper-turbo" => Symbol::Brand(include_bytes!("../../assets/brands/openai.svg")),
        _ => Symbol::Lucide(Icon::Cpu),
    };
    symbol(mark, 22., p.ink)
}

// See docs/model-benchmarks.md. Keep unmatched packages and cloud services unrated.
fn ratings(id: &str) -> Option<(f32, f32)> {
    Some(match id {
        "parakeet-v2" => (10., 9.7),
        "parakeet-v3" => (9.9, 9.6),
        "cohere-transcribe-2.0-nano" => (9.8, 9.7),
        "miskal-en" => (9.4, 9.2),
        "miskal-en-lm" => (7.6, 9.3),
        "canary-180m" => (8.6, 9.7),
        "whisper-base" => (7.6, 9.1),
        "cohere-transcribe" => (7.4, 9.8),
        "cohere-transcribe-2.0" => (5.9, 9.8),
        "whisper-small" => (3.8, 9.4),
        "distil-large-v3.5" => (2.4, 9.6),
        "whisper-large-v3" => (1., 9.5),
        _ => return None,
    })
}

impl Workspace {
    pub(super) fn init_previews(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let offline = models::catalog().iter().map(|m| m.id.clone());
        // Two Groq choices and at most one custom model.
        for id in offline
            .chain(["local-info".to_string(), "cloud-info".to_string()])
            .chain((0..3).map(|i| format!("cloud-{i}")))
        {
            let trigger = model_menu::Trigger::new(cx);
            let open = id.clone();
            cx.on_focus(&trigger.focus, w, move |v, _, cx| {
                v.library.preview = Some(open.clone());
                cx.notify();
            })
            .detach();
            let close = id.clone();
            cx.on_blur(&trigger.focus, w, move |v, _, cx| {
                if v.library.preview.as_ref() == Some(&close) {
                    v.library.preview = None;
                    cx.notify();
                }
            })
            .detach();
            self.library.previews.insert(id, trigger);
        }
    }

    pub(super) fn preview_button(
        &self,
        id: &str,
        name: &str,
        model: Option<&models::Model>,
        status: &str,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let trigger = &self.library.previews[id];
        let bounds = trigger.bounds.clone();
        let opened = self.library.preview.as_deref() == Some(id);
        let hover = id.to_owned();
        let click = hover.clone();
        let heading = matches!(id, "local-info" | "cloud-info");
        let (mut description, coverage, size): (String, String, String) = if let Some(m) = model {
            let mut description = m.blurb.clone();
            if m.files.iter().any(|file| file.path.contains(".int8.")) {
                description.push_str(" INT8");
            } else if m.files.iter().any(|file| file.path.ends_with("-Q8_0.gguf")) {
                description.push_str(" Q8_0");
            }
            (
                description,
                model_picker::languages(m),
                models_view::bytes(if self.library.installed.get(id) == Some(&true) {
                    m.disk_bytes
                } else {
                    m.download_bytes
                }),
            )
        } else if id == "cloud-info" {
            ("Cloud requires an API key and sends speech and custom vocabulary to your provider.".into(),String::new(),String::new())
        } else if id == "local-info" {
            (
                format!(
                    "Models use {}. Download once. Files stay on this computer. Local speech needs no provider key. Leave cloud fallback off to keep audio local. Resume interrupted downloads here or choose a compatible model.",
                    models_view::bytes(self.library.storage_bytes)
                ),
                String::new(),
                String::new(),
            )
        } else if matches!(name, "Whisper Large v3" | "Whisper Large v3 Turbo") {
            (
                "Hosted speech recognition".into(),
                "99 languages".into(),
                "Cloud".to_owned(),
            )
        } else {
            (
                "Hosted speech recognition".into(),
                "Languages depend on provider".into(),
                "Cloud".to_owned(),
            )
        };
        if !status.is_empty() {
            description = format!("{status}\n{description}");
        }
        let scores = ratings(id);
        let spoken = scores.map_or_else(
            || "Speed and accuracy not measured".to_owned(),
            |(speed, accuracy)| {
                format!(
                    "Relative speed {speed} and accuracy {accuracy} out of 10 on 73 English speakers"
                )
            },
        );
        let button = hstack()
            .justify_center()
            .size(px(26.))
            .rounded(px(5.))
            .cursor_pointer()
            .id(SharedString::from(format!("preview-{id}")))
            .role(Role::Button)
            .aria_expanded(opened)
            .aria_label(if heading {
                description.clone()
            } else {
                format!("Preview {name}. {description}. {coverage}. {size}. {spoken}")
            })
            .track_focus(&trigger.focus)
            .keyboard_focus(p.keyboard_cues, move |d| d.border_1().border_color(p.ring))
            .on_hover(cx.listener(move |v, over: &bool, w, cx| {
                if *over {
                    v.library.preview = Some(hover.clone());
                } else if v.library.preview.as_ref() == Some(&hover)
                    && !v.library.previews[&hover].focus.is_focused(w)
                {
                    v.library.preview = None;
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |v, _, w, cx| {
                cx.stop_propagation();
                w.focus(&v.library.previews[&click].focus, cx);
                v.library.preview = Some(click.clone());
                cx.notify();
            }))
            .child(glyph(Icon::Info, 16., p.quiet));
        let mut anchor = hstack()
            .flex_shrink_0()
            .on_children_prepainted(move |children, _, _| {
                if let Some(b) = children.first() {
                    bounds.set(*b);
                }
            })
            .child(button);
        if opened {
            let rect = trigger.bounds.get();
            let metric = |label: &'static str, n: f32| {
                hstack()
                    .gap(px(8.))
                    .child(text(label, 12., p.ink).w(px(64.)))
                    .child(hstack().flex_1().gap(px(1.)).children((0..10).map(|index| {
                        let fill = (n - index as f32).clamp(0., 1.);
                        div()
                            .flex_1()
                            .h(px(10.))
                            .bg(p.border)
                            .child(div().w(relative(fill)).h_full().bg(p.ink))
                    })))
                    .child(text(format!("{n}/10"), 12., p.ink).w(px(44.)).text_right())
            };
            let popup = vstack()
                .w(px(282.))
                .gap(px(5.))
                .p(px(12.))
                .bg(p.bg)
                .border_1()
                .border_color(p.border)
                .rounded(px(10.))
                .shadow_lg()
                .occlude()
                .id("model-preview")
                .on_mouse_down_out(cx.listener(move |v, event: &MouseDownEvent, _, cx| {
                    if !rect.contains(&event.position) {
                        v.library.preview = None;
                        cx.notify();
                    }
                }))
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(text(name.to_owned(), 14., p.ink).font_weight(FontWeight::MEDIUM))
                .child(note(description, p))
                .when(!heading, |d| {
                    d.child(note(coverage, p))
                        .when_some(scores, |d, (speed, accuracy)| {
                            d.child(metric("Speed", speed))
                                .child(metric("Accuracy", accuracy))
                        })
                        .child(
                            hstack()
                                .gap(px(8.))
                                .child(text("Size", 12., p.ink).w(px(64.)))
                                .child(note(size, p)),
                        )
                })
                .when(scores.is_some(), |d| {
                    d.child(note("Relative CPU speed · English accuracy", p))
                });
            anchor = anchor.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopCenter)
                        .attach(rect, Anchor::BottomCenter)
                        .snap_to_window_with_margin(px(8.))
                        .offset(point(px(0.), px(5.)))
                        .child(popup),
                )
                .with_priority(2),
            );
        }
        div().focus_target().flex_shrink_0().child(anchor)
    }
}

#[cfg(test)]
mod tests {
    use super::{models, ratings};
    #[test]
    fn relative_scores_are_bounded_and_do_not_cross_providers() {
        let mut previous = 10.;
        for id in ["whisper-base", "whisper-small", "whisper-large-v3"] {
            let m = models::find(id).unwrap();
            assert!(!m.retired());
            assert_eq!(m.runtime, "faster-whisper");
            assert!(m.auto_language);
            assert_eq!(
                m.download_bytes,
                m.files.iter().map(|f| f.bytes).sum::<u64>()
            );
            let (speed, accuracy) = ratings(id).unwrap();
            assert!(speed > 0. && speed <= previous);
            assert!((0. ..=10.).contains(&accuracy));
            previous = speed;
        }
        assert_eq!(ratings("miskal-en"), Some((9.4, 9.2)));
        assert_eq!(ratings("miskal-en-lm"), Some((7.6, 9.3)));
        assert_eq!(ratings("cloud-0"), None);
        assert_eq!(ratings("whisper-turbo"), None);
        assert_eq!(ratings("cohere-transcribe-2.0-nano"), Some((9.8, 9.7)));
        for model in models::catalog().iter().filter(|m| !m.retired()) {
            let Some((speed, accuracy)) = ratings(&model.id) else {
                continue;
            };
            assert!((1. ..=10.).contains(&speed));
            assert!((0. ..=10.).contains(&accuracy));
        }
    }
}
