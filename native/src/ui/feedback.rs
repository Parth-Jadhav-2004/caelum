//! Persistent in-page errors and dismissible desktop notifications use
//! different lifetimes. A dismissed toast must never hide a failed save.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Action {
    ToggleDetails,
    ShowError,
    DismissError,
    DismissUpdate,
    ReviewUpdate,
    RestartUpdate,
}
#[derive(Clone, Copy)]
enum ErrorToast {
    Brief,
    Details,
}

#[derive(Default)]
pub(super) struct Feedback {
    error: Option<String>,
    details: bool,
    popup: Option<ErrorToast>,
    popup_id: u64,
    pub update_dismissed: bool,
    pub dictation: Option<String>,
}
impl Feedback {
    // The Windows service keeps this message on Home across navigation.
    // Only use local text and typed errors, never a provider's response body.
    pub fn observe_dictation(&mut self, event: &Event, kind: Kind, phase: Phase, limit: u32) {
        use session::Problem;
        let value = match event {
            Event::Forget | Event::Phase(Phase::Starting, Kind::Dictation) => None,
            Event::Phase(Phase::Processing, Kind::Dictation) if phase == Phase::Retry => None,
            Event::Meter(level)
                if kind == Kind::Dictation
                    && level.full
                    && level.duration_ms() >= limit as usize * 1000 =>
            {
                Some("Recording reached its configured limit and was finalized.".into())
            }
            Event::RetryProblem(online::Failure::MissingModel) => {
                Some("Speech model not downloaded".into())
            }
            Event::RetryProblem(error) => Some(error.to_string()),
            Event::Notice(notice) if notice.kind == Kind::Dictation => match notice.problem {
                Problem::Microphone => Some(
                    "Microphone unavailable. Choose a microphone in Caelum Settings and test it."
                        .into(),
                ),
                Problem::Disconnect | Problem::Interrupted => Some(
                    "Capture interrupted; no text inserted. Check the microphone and record again."
                        .into(),
                ),
                Problem::Expired => {
                    let expiry = "Retry window expired. Pending audio discarded. Record again.";
                    Some(match &self.dictation {
                        Some(reason) => format!("{reason} — {expiry}"),
                        None => expiry.into(),
                    })
                }
                _ => return,
            },
            _ => return,
        };
        self.dictation = value;
    }
    pub fn is_save_error(&self, message: &str) -> bool {
        self.popup.is_some() && self.error.as_deref() == Some(message)
    }
    pub fn saved(&mut self) {
        self.error = None;
        self.details = false;
        self.popup = None;
    }
}
fn brief(message: &str) -> &str {
    if message.split_whitespace().count() <= 8 {
        return message;
    }
    let lc = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lc.contains(word));
    if has(&["without encryption", "unencrypted"]) {
        "Key saved without encryption."
    } else if has(&["network", "internet", "connect", "timeout"]) {
        "Connection lost. Try again."
    } else if has(&["credential", "api key", "provider key"]) {
        "Check your API key, then retry."
    } else if has(&["microphone", "capture", "speech"]) {
        "Couldn’t hear you. Check your microphone."
    } else {
        "Couldn’t finish. Try again."
    }
}

impl Workspace {
    pub(super) fn failed_save(&mut self, error: &anyhow::Error, cx: &mut Context<Self>) {
        self.feedback.error = Some(error.to_string());
        self.error_toast(ErrorToast::Brief, cx);
    }

    fn error_toast(&mut self, popup: ErrorToast, cx: &mut Context<Self>) {
        self.feedback.popup = Some(popup);
        self.feedback.popup_id += 1;
        let id = self.feedback.popup_id;
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = weak.update(cx, |v, cx| {
                if id == v.feedback.popup_id && v.feedback.popup.take().is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn feedback_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::ToggleDetails => self.feedback.details = !self.feedback.details,
            Action::DismissError => self.feedback.popup = None,
            Action::ShowError => self.error_toast(ErrorToast::Details, cx),
            Action::DismissUpdate => self.feedback.update_dismissed = true,
            Action::RestartUpdate => {
                if let Some(update) = &self.update
                    && self.pending
                    && !update.rollback
                    && self.cfg.desktop.update_channel == "stable"
                {
                    self.dispatch(
                        Cmd::Update(release::Action::Install(update.version.clone())),
                        w,
                        cx,
                    );
                }
            }
            Action::ReviewUpdate => {
                self.feedback.update_dismissed = true;
                self.go(Page::Settings, w, cx);
                self.tab = Tab::Updates;
            }
        }
    }

    pub(super) fn settings_alerts(&self, mut page: Div, cx: &Context<Self>) -> Div {
        let p = self.p;
        if let Some(message) = &self.feedback.error {
            let expanded = self.feedback.details;
            let label = "Couldn’t save. Try again.";
            let summary = hstack()
                .focus_target()
                .id("save-details")
                .role(Role::Button)
                .aria_label("Details")
                .aria_expanded(expanded)
                .tab_index(0)
                .cursor_pointer()
                .w_full()
                .h(px(32.))
                .items_start()
                .pt(px(4.))
                .gap(px(5.))
                .keyboard_focus(p.keyboard_cues, move |s| {
                    s.bg(p.bg).shadow(vec![
                        BoxShadow::new(px(0.), px(0.), p.ring).spread_radius(px(2.)),
                    ])
                })
                .on_click(cx.listener(|v, _, w, cx| {
                    v.dispatch(Cmd::Feedback(Action::ToggleDetails), w, cx)
                }))
                .child(text(if expanded { "▼" } else { "▶" }, 12., p.ink).line_height(px(21.)))
                .child(text("Details", 14., p.ink).line_height(px(21.)));
            page = page.child(
                vstack()
                    .id("save-failed")
                    .role(Role::Alert)
                    .aria_label(label)
                    .child(text(label, 14., p.ink).line_height(px(21.)))
                    .child(summary)
                    .when(expanded, |d| {
                        d.child(
                            text(format!("Not saved: {message}"), 14., p.ink).line_height(px(21.)),
                        )
                    }),
            );
        }
        if self.key_status.contains(&credentials::Storage::File) {
            let label = "API keys are stored unencrypted on this device.";
            let review = "Review key storage";
            page = page.child(
                vstack()
                    .id("file-key-warning")
                    .role(Role::Alert)
                    .aria_label(label)
                    .items_start()
                    .p(px(16.))
                    .rounded(px(8.))
                    .bg(p.hover)
                    .child(text(label, 14., p.ink).font_weight(FontWeight::MEDIUM))
                    .child(
                        text(
                            "Unlock your desktop keyring, then save your keys again.",
                            14.,
                            p.ink,
                        )
                        .mt(px(8.)),
                    )
                    .child(InlineButton::plain(
                        button(
                            p,
                            cx,
                            "review-storage",
                            review,
                            Tone::QuietOn(p.hover),
                            Cmd::ManageKeys,
                        )
                        .text_color(p.primary),
                        review,
                    )),
            );
        }
        page
    }

    pub(super) fn notification(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let p = self.p;
        let (title, body, icon, action, close) = if let (Some(message), Some(popup)) =
            (&self.feedback.error, self.feedback.popup)
        {
            match popup {
                ErrorToast::Brief => (
                    brief(message),
                    None,
                    Some(Icon::OctagonX),
                    Some(("Details", Action::ShowError)),
                    Action::DismissError,
                ),
                ErrorToast::Details => (message.as_str(), None, None, None, Action::DismissError),
            }
        } else {
            if self.feedback.update_dismissed {
                return None;
            }
            let update = self.update.as_ref()?;
            let (title, body) = if update.rollback {
                (
                    "Switch to Stable",
                    format!("Caelum {} is an older Stable release.", update.version),
                )
            } else {
                update_copy(&update.version, self.pending)
            };
            (
                title,
                Some(body),
                Some(Icon::Info),
                Some(
                    if cfg!(windows)
                        && self.pending
                        && !update.rollback
                        && self.cfg.desktop.update_channel == "stable"
                    {
                        ("Update & restart", Action::RestartUpdate)
                    } else {
                        ("Review update", Action::ReviewUpdate)
                    },
                ),
                Action::DismissUpdate,
            )
        };
        // Sonner uses the system font for the whole notification, including its action.
        let system = ".SystemUIFont";
        let description = rgb(if p.dark { 0xe8e8e8 } else { 0x3f3f3f });
        let copy = vstack()
            .flex_1()
            .gap(px(2.))
            .child(
                text(title.to_owned(), 13., p.ink)
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(19.5)),
            )
            .when_some(body, |d, value| {
                d.child(text(value, 13., description.into()).line_height(px(18.2)))
            });
        let compact = self.shell.width <= 600.;
        let card = hstack()
            .id("notification")
            .font_family(system)
            .role(Role::Status)
            .aria_label(title.to_owned())
            .absolute()
            .occlude()
            .bottom(px(if compact { 16. } else { 24. }))
            .when(compact, |v| v.left(px(16.)).right(px(16.)))
            .when(!compact, |v| v.w(px(356.)).right(px(24.)))
            .rounded(px(10.))
            .bg(p.popover)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .p(px(16.))
            .gap(px(6.));
        let close_button = hstack()
            .id("dismiss-notification")
            .role(Role::Button)
            .aria_label("Close toast")
            .tab_index(0)
            .absolute()
            // The close button is translated by 35% of its diameter.
            .top(px(-7.))
            .left(px(-7.))
            .size(px(20.))
            .rounded_full()
            .cursor_pointer()
            .justify_center()
            .bg(p.popover)
            .border_1()
            .border_color(p.border)
            .hover(move |s| s.bg(p.hover))
            .keyboard_focus(p.keyboard_cues, move |s| s.border_color(p.ring))
            .on_click(cx.listener(move |v, _, w, cx| v.dispatch(Cmd::Feedback(close), w, cx)))
            .child(glyph(Icon::X, 12., p.ink));
        Some(
            card.child(close_button)
                .when_some(icon, |d, icon| {
                    d.child(
                        glyph(icon, 16., p.ink)
                            .ml(px(-4.))
                            .mr(px(5.))
                            .flex_shrink_0(),
                    )
                })
                .child(copy)
                .when_some(action, |d, (label, action)| {
                    let face = Font {
                        weight: FontWeight::MEDIUM,
                        ..font(system)
                    };
                    let width = run_width(window, label, 12., face) + px(16.);
                    d.child(
                        button(
                            p,
                            cx,
                            "notification-action",
                            label,
                            Tone::Primary,
                            Cmd::Feedback(action),
                        )
                        .h(px(24.))
                        .w(width)
                        .line_height(px(18.))
                        .px(px(8.))
                        .bg(p.ink)
                        .text_color(p.popover)
                        .text_size(px(12.))
                        .rounded(px(4.)),
                    )
                }),
        )
    }
}

fn update_copy(version: &str, queued: bool) -> (&'static str, String) {
    if queued {
        (
            "Update ready to install",
            format!("Caelum {version} is downloaded and ready to install."),
        )
    } else {
        (
            "New update available",
            format!("Caelum {version} is available."),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ErrorToast, Feedback, brief, update_copy};
    #[test]
    fn dismissing_the_popup_does_not_clear_the_save_error() {
        let mut state = Feedback {
            error: Some("Access denied".into()),
            popup: Some(ErrorToast::Brief),
            details: true,
            ..Feedback::default()
        };
        state.popup.take();
        assert_eq!(state.error.as_deref(), Some("Access denied"));
        state.saved();
        assert!(state.error.is_none() && !state.details);
        assert_eq!(brief("Access denied"), "Access denied");
    }
    #[test]
    fn dictation_messages_follow_retries_and_distinguish_a_fixture_ending_from_a_limit() {
        use super::{Event, Kind::Dictation, Level, Phase, audio, online, session};
        let mut state = Feedback::default();
        let meter = |seconds| {
            Event::Meter(Level {
                full: true,
                samples: audio::RATE * seconds,
                ..Level::default()
            })
        };
        state.observe_dictation(&meter(2), Dictation, Phase::Listening, 10);
        assert!(state.dictation.is_none());
        state.observe_dictation(&meter(10), Dictation, Phase::Listening, 10);
        assert!(
            state
                .dictation
                .as_ref()
                .unwrap()
                .contains("configured limit")
        );
        state.observe_dictation(
            &Event::RetryProblem(online::Failure::MissingModel),
            Dictation,
            Phase::Retry,
            10,
        );
        assert_eq!(
            state.dictation.as_deref(),
            Some("Speech model not downloaded")
        );
        state.observe_dictation(
            &Event::Phase(Phase::Processing, Dictation),
            Dictation,
            Phase::Retry,
            10,
        );
        assert!(state.dictation.is_none());
        state.observe_dictation(
            &Event::RetryProblem(online::Failure::NoMemory),
            Dictation,
            Phase::Retry,
            10,
        );
        state.observe_dictation(
            &Event::Notice(session::Notice {
                kind: Dictation,
                problem: session::Problem::Expired,
            }),
            Dictation,
            Phase::Idle,
            10,
        );
        assert!(state.dictation.as_ref().unwrap().contains("expired"));
        assert!(
            state
                .dictation
                .as_ref()
                .unwrap()
                .contains(&online::Failure::NoMemory.to_string())
        );
        state.observe_dictation(&Event::Forget, Dictation, Phase::Idle, 10);
        assert!(state.dictation.is_none());
    }

    #[test]
    fn queued_and_available_updates_have_distinct_prompts() {
        assert_eq!(
            update_copy("1.2.3", false),
            ("New update available", "Caelum 1.2.3 is available.".into())
        );
        assert_eq!(
            update_copy("1.2.3", true),
            (
                "Update ready to install",
                "Caelum 1.2.3 is downloaded and ready to install.".into()
            )
        );
    }
}
