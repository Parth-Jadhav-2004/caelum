use super::*;
use chrono::DateTime;
use std::cell::Cell;

const HOME_HISTORY_ROWS: u32 = 3;

impl Page {
    pub(super) fn history_limit(self, latest: Option<&Entry>, limit: u32) -> u32 {
        // Insertion help also looks for an undelivered result beyond the preview.
        if self == Self::Home && latest.is_none_or(|entry| entry.copied == 0) {
            HOME_HISTORY_ROWS
        } else {
            limit
        }
    }
}

fn insertion_help(entry: &Entry, activity: &activity::Activity) -> Option<&'static str> {
    if entry.copied == 0 {
        return None;
    }
    Some(if activity.saved_transcript(&entry.id).is_some() {
        "Text wasn’t inserted. Open History and choose Copy transcript on the saved row."
    } else {
        "Text wasn’t inserted. Select View transcript. Before dictating again, click in an editable field."
    })
}

const ROW_HEIGHT: f32 = 88.;
const ROW_GAP: f32 = 12.;
const DAY_GAP: f32 = 32.;

// The details button is the keyboard equivalent of clicking the row body.
#[derive(IntoElement)]
struct TranscriptRow {
    key: SharedString,
    history_top: Option<Pixels>,
    time: Div,
    text: Div,
    buttons: [Option<Stateful<Div>>; 3],
    background: Hsla,
    ring: Hsla,
    keyboard_cues: bool,
}
impl RenderOnce for TranscriptRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.key, cx, |_, cx| {
            let handles = std::array::from_fn::<_, 3, _>(|_| cx.focus_handle().tab_stop(true));
            (handles, Cell::new(false))
        });
        let (handles, measured) = state.read(cx);
        let visible = handles.iter().any(|handle| handle.is_focused(window));
        // Match content-visibility:auto. Prepare text 1.5 viewports ahead,
        // retaining measured rows on the way back. Offscreen rows initially
        // reserve 88px of content plus padding, with all controls mounted.
        let render_text = measured.get()
            || visible
            || self
                .history_top
                .is_none_or(|top| top < window.viewport_size().height * 2.5);
        measured.set(render_text);
        let (bg, ring) = (self.background, self.ring);
        let handles = handles.clone();
        let actions = hstack()
            .flex_shrink_0()
            .id("row-actions")
            .on_click(|_, _, cx| cx.stop_propagation())
            .children(
                self.buttons
                    .into_iter()
                    .zip(&handles)
                    .filter_map(|(btn, handle)| {
                        let btn = btn?;
                        Some(
                            btn.track_focus(handle)
                                .keyboard_focus(self.keyboard_cues, move |s| {
                                    s.bg(bg).shadow(vec![
                                        BoxShadow::new(px(0.), px(0.), ring.opacity(0.5))
                                            .spread_radius(px(3.)),
                                    ])
                                }),
                        )
                    }),
            );
        let row = hstack().items_start().gap(px(16.));
        if render_text {
            row.child(self.time).child(self.text).child(actions)
        } else {
            row.child(div().flex_1().h(px(ROW_HEIGHT))).child(actions)
        }
    }
}

fn local_time(entry: &Entry) -> Option<DateTime<Local>> {
    Some(
        DateTime::parse_from_rfc3339(&entry.created_at)
            .ok()?
            .with_timezone(&Local),
    )
}
fn day_label(entry: &Entry) -> String {
    let Some(date) = local_time(entry).map(|d| d.date_naive()) else {
        return String::new();
    };
    let today = Local::now().date_naive();
    if date == today {
        "Today".into()
    } else if date == today - Days::new(1) {
        "Yesterday".into()
    } else {
        date.format("%-d %B %Y").to_string()
    }
}
pub(super) fn language(value: &str) -> &str {
    match value.split(['-', '_']).next().unwrap_or("") {
        "" | "auto" => "Auto",
        "mixed" => "Multiple languages",
        "en" => "English",
        "de" => "German",
        "fr" => "French",
        "it" => "Italian",
        "hi" => "Hindi",
        "ja" => "Japanese",
        "zh" => "Chinese",
        "es" => "Spanish",
        "pt" => "Portuguese",
        "nl" => "Dutch",
        "ru" => "Russian",
        "ko" => "Korean",
        "ar" => "Arabic",
        "tr" => "Turkish",
        "bg" => "Bulgarian",
        "cs" => "Czech",
        "da" => "Danish",
        "el" => "Greek",
        "et" => "Estonian",
        "fi" => "Finnish",
        "hr" => "Croatian",
        "hu" => "Hungarian",
        "lt" => "Lithuanian",
        "lv" => "Latvian",
        "mt" => "Maltese",
        "pl" => "Polish",
        "ro" => "Romanian",
        "sk" => "Slovak",
        "sl" => "Slovenian",
        "sv" => "Swedish",
        "uk" => "Ukrainian",
        "vi" => "Vietnamese",
        "af" => "Afrikaans",
        "am" => "Amharic",
        "as" => "Assamese",
        "az" => "Azerbaijani",
        "ba" => "Bashkir",
        "be" => "Belarusian",
        "bn" => "Bengali",
        "bs" => "Bosnian",
        "fa" => "Persian",
        "gu" => "Gujarati",
        "he" => "Hebrew",
        "hy" => "Armenian",
        "id" => "Indonesian",
        "is" => "Icelandic",
        "ka" => "Georgian",
        "kk" => "Kazakh",
        "km" => "Khmer",
        "kn" => "Kannada",
        "ku" => "Kurdish",
        "ky" => "Kyrgyz",
        "lo" => "Lao",
        "mk" => "Macedonian",
        "ml" => "Malayalam",
        "mn" => "Mongolian",
        "mr" => "Marathi",
        "ms" => "Malay",
        "my" => "Burmese",
        "no" => "Norwegian",
        "or" => "Odia",
        "pa" => "Punjabi",
        "si" => "Sinhala",
        "sq" => "Albanian",
        "sr" => "Serbian",
        "ta" => "Tamil",
        "te" => "Telugu",
        "tg" => "Tajik",
        "th" => "Thai",
        "tk" => "Turkmen",
        "tt" => "Tatar",
        "ur" => "Urdu",
        "uz" => "Uzbek",
        "yue" => "Cantonese",
        _ => value,
    }
}
fn streak(summary: &Summary, today: NaiveDate) -> i64 {
    let active = |day: &NaiveDate| summary.activity.get(day).is_some_and(|v| *v > 0);
    let mut day = if active(&today) {
        today
    } else {
        today - Days::new(1)
    };
    let mut n = 0;
    while active(&day) {
        n += 1;
        day -= chrono::TimeDelta::days(1);
    }
    n
}
const EXPORT_WARNING: &str =
    "Exports contain unencrypted transcripts. Exported files remain after history deletion.";

fn transcript_text(value: &str, p: Palette) -> Div {
    div()
        .min_w_0()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(p.ink)
        .child(StyledText::new(value.to_owned()))
}
// CSS pre-wrap hangs the space at a soft break. GPUI includes that space
// in the line width, so let it occupy the gutter without changing the
// original text.
fn hanging_space(cx: &App) -> Pixels {
    let system = cx.text_system();
    let inter = system.resolve_font(&font("Inter"));
    system
        .advance(inter, px(14.), ' ')
        .map(|size| size.width)
        .unwrap_or_default()
}
fn figures() -> FontFeatures {
    FontFeatures(Arc::new(vec![
        ("cv11".into(), 1),
        ("ss01".into(), 1),
        ("tnum".into(), 1),
    ]))
}

fn inline_font(weight: FontWeight) -> Font {
    Font {
        weight,
        features: FontFeatures(Arc::new(vec![("cv11".into(), 1), ("ss01".into(), 1)])),
        ..font("Inter")
    }
}
pub(super) fn inline_width(window: &Window, value: &str, size: f32, weight: FontWeight) -> Pixels {
    run_width(window, value, size, inline_font(weight))
}
pub(super) fn inline_words(
    window: &Window,
    value: &str,
    size: f32,
    weight: FontWeight,
    color: Hsla,
) -> Div {
    let font = inline_font(weight);
    let width = |s: &str| run_width(window, s, size, font.clone());
    hstack()
        .min_w_0()
        .flex_wrap()
        .font_weight(weight)
        .gap_x(width(" "))
        .children(value.split_whitespace().map(|word| {
            text(word.to_owned(), size, color)
                .w(width(word))
                .whitespace_nowrap()
                .flex_shrink_0()
        }))
}

fn stats(summary: &Summary, p: Palette, window: &Window) -> Stateful<Div> {
    let features = figures();
    let width = |s: &str, size, weight| {
        run_width(
            window,
            s,
            size,
            Font {
                weight,
                features: features.clone(),
                ..font("Inter")
            },
        )
    };
    let mut line = hstack()
        .id("activity")
        .role(Role::Group)
        .aria_label("Today’s activity")
        .items_baseline()
        .min_h(px(48.))
        .flex_wrap()
        .gap_x(px(32.))
        .gap_y(px(8.))
        .font_features(features.clone())
        .whitespace_nowrap()
        .border_b_1()
        .border_color(p.border)
        .pb(px(24.))
        .flex_shrink_0();
    for (label, value) in [
        ("Words today", number(summary.today_words)),
        ("Words/min", format!("{:.0}", summary.wpm)),
        (
            "Day streak",
            number(streak(summary, Local::now().date_naive())),
        ),
    ] {
        let value_width = width(&value, 20., FontWeight::BOLD);
        let label_width = width(label, 16., FontWeight::NORMAL);
        line = line.child(
            hstack()
                .items_baseline()
                .gap(px(8.))
                .flex_shrink_0()
                .child(
                    text(value, 20., p.ink)
                        .font_weight(FontWeight::BOLD)
                        .w(value_width),
                )
                .child(
                    text(label, 16., p.quiet)
                        .line_height(px(24.))
                        .w(label_width),
                ),
        );
    }
    line
}
impl Workspace {
    pub(super) fn native_shortcut(&self) -> bool {
        crate::config::resolve_backend(&self.cfg.app.backend) != "portable"
    }
    fn detail(&self) -> String {
        if let Some((value, _)) = &self.notice
            && self.phase == Phase::Idle
        {
            return value.clone();
        }
        if self.phase == Phase::Idle
            && let Some(entry) = &self.latest
            && let Some(help) = insertion_help(entry, &self.activity)
        {
            return help.into();
        }
        let cfg = &self.cfg.stt;
        match self.phase {
            Phase::Starting | Phase::Listening => "Recording…",
            Phase::Processing | Phase::Refining => "Turning your speech into text…",
            Phase::WaitingForFocus => "Return to the original field within 60 seconds to insert your text. Escape cancels.",
            Phase::Retry => self.result_detail.as_deref().unwrap_or(
                "Retry or cancel before the recording expires. Pending audio stays in memory only.",
            ),
            Phase::Idle if self.model_resting() => "The model will load when you next dictate.",
            Phase::Idle if self.result_detail.is_some() => {
                self.result_detail.as_deref().unwrap_or_default()
            }
            Phase::Paused => "Resume to use the recording shortcut.",
            Phase::Stopped => "Start the service to record.",
            Phase::Idle if self.library.loading.is_some() => "Getting the local model ready.",
            Phase::Idle if cfg.engine == "local" && cfg.local_model.is_empty() => {
                "Open Models to download a model."
            }
            Phase::Idle
                if cfg.engine == "local"
                    && self.library.installed.get(&cfg.local_model) == Some(&false) =>
            {
                "Speech model not downloaded"
            }
            Phase::Idle if cfg.engine == "local" => "Your local speech model is selected.",
            Phase::Idle => "Audio is sent to your provider.",
        }
        .to_owned()
    }
    pub(super) fn home(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let native = self.native_shortcut();
        let recording = matches!(self.phase, Phase::Starting | Phase::Listening);
        let mut header = hstack()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .flex_shrink_0();
        let heading = hstack()
            .id("main-title")
            .when(self.page != Page::Settings, |d| {
                d.track_focus(&self.heading_focus)
            })
            .role(Role::Heading)
            .gap_x(px(5.))
            .gap_y_0()
            .flex_wrap()
            .text_size(px(20.))
            .line_height(px(28.))
            .font_weight(FontWeight::MEDIUM);
        if native && self.shell.shortcut.is_some() {
            header = header.child(
                heading
                    .aria_label("Change recording shortcut")
                    .child(self.shortcut_button(true, cx)),
            );
        } else if native {
            let shortcut = controls::format_hotkey(&self.cfg.app.hotkey);
            let verb = if self.cfg.app.recording_mode == "toggle" {
                "Press"
            } else {
                "Hold"
            };
            let title = heading
                .aria_label(format!("{verb} {shortcut} to dictate"))
                .child(div().relative().top(px(-2.)).child(verb))
                .child(
                    keycaps(&shortcut, p, true).when(!self.phase.busy(), |keys| {
                        keys.role(Role::Button)
                            .aria_label(format!(
                                "Change recording shortcut, currently {}",
                                shortcut
                            ))
                            .tab_index(0)
                            .cursor_pointer()
                            .rounded(px(8.))
                            .keyboard_focus(p.keyboard_cues, move |s| {
                                s.bg(p.hover).shadow(vec![
                                    BoxShadow::new(px(0.), px(0.), p.ring).spread_radius(px(2.)),
                                ])
                            })
                            .tooltip(|w, cx| {
                                gpui_component::tooltip::Tooltip::new("Change recording shortcut")
                                    .build(w, cx)
                            })
                            .on_click(
                                cx.listener(|v, _, w, cx| v.dispatch(Cmd::ListenShortcut, w, cx)),
                            )
                    }),
                )
                .child(div().relative().top(px(-2.)).child("to dictate"));
            header = header.child(title);
            if recording {
                header = header.child(button(
                    p,
                    cx,
                    "finish",
                    "Finish recording",
                    Tone::Secondary,
                    Cmd::Control(CaptureAction::Finish),
                ));
            }
        } else {
            let title = "Record, finish, and return to your writing";
            let action = if recording {
                CaptureAction::Finish
            } else {
                CaptureAction::Start
            };
            let enabled = recording || self.phase == Phase::Idle;
            header = header.child(heading.aria_label(title).child(title)).child(
                button(
                    p,
                    cx,
                    "record",
                    if recording {
                        "Finish recording"
                    } else {
                        "Record"
                    },
                    if enabled {
                        Tone::Secondary
                    } else {
                        Tone::DisabledSecondary(p.panel)
                    },
                    Cmd::Control(action),
                )
                .flex_row_reverse()
                .px(px(12.))
                .child(glyph(
                    if recording { Icon::Square } else { Icon::Mic },
                    16.,
                    if enabled {
                        p.ink
                    } else {
                        disabled_color(p.panel, p.ink)
                    },
                )),
            );
        }
        header = header.child(self.dropdown(
            "engine",
            "Transcription engine",
            &self.draft.stt.engine,
            &[("online", "Cloud"), ("local", "Local")],
            cx,
        ));
        let mut card = panel(p).gap(px(24.)).child(header);
        let needs_setup = if self.cfg.stt.engine == "local" {
            self.cfg.stt.local_model.is_empty()
                || self.library.installed.get(&self.cfg.stt.local_model) == Some(&false)
        } else {
            matches!(
                self.key_status[0],
                credentials::Storage::Missing | credentials::Storage::Unavailable
            )
        };
        if needs_setup {
            card = card.child(hstack().child(button(
                p,
                cx,
                "configure-models",
                if self.cfg.stt.engine == "local" {
                    "Choose an offline model"
                } else {
                    "Set up online transcription"
                },
                Tone::NeutralOn(p.panel),
                Cmd::Page(Page::Models),
            )));
        }
        if !native {
            card = card.child(
                hstack()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(note("Recording shortcut", p))
                    .child(self.shortcut_button(false, cx))
                    .when_some(self.shortcut_label.as_ref(), |row, description| {
                        row.child(note(format!("Active shortcut: {description}"), p))
                    }),
            );
        }
        if let Err(error) = &self.shortcut {
            card = card.child(note(error.clone(), p));
        }
        let message = self.detail();
        // Keep actions together. Flex places them under the status when
        // the card can't also fit a readable column of instructions.
        let state = if self.phase == Phase::Retry || self.latest.is_some() {
            inline_words(window, &message, 14., FontWeight::NORMAL, p.quiet)
        } else {
            text(message.clone(), 14., p.quiet)
        };
        let mut status = hstack()
            .min_h(px(96.))
            .flex_wrap()
            .gap(px(12.))
            .flex_shrink_0()
            .child(
                state
                    .flex_1()
                    .min_w(px(168.))
                    .id("dictation-state")
                    .role(Role::Status)
                    .aria_label(message),
            );
        let mut actions = hstack()
            .flex_shrink_0()
            .max_w_full()
            .flex_wrap()
            .gap(px(12.));
        let mut revealed = None;
        if let Some(entry) = &self.latest
            && entry.copied == 1
        {
            let opened = self.opened.as_deref() == Some("latest");
            let label = "View transcript";
            let summary = hstack()
                .focus_target()
                .id("view-last")
                .role(Role::Button)
                .aria_label(label)
                .aria_expanded(opened)
                .tab_index(0)
                .cursor_pointer()
                .gap(hanging_space(cx))
                .h(px(32.))
                .items_start()
                .pt(px(4.))
                .flex_shrink_0()
                .when(opened, |d| d.w_full())
                .keyboard_focus(p.keyboard_cues, move |s| {
                    s.bg(p.panel).shadow(vec![
                        BoxShadow::new(px(0.), px(0.), p.ring).spread_radius(px(2.)),
                    ])
                })
                .on_click(cx.listener(|v, _, w, cx| v.dispatch(Cmd::View("latest".into()), w, cx)))
                .child(text(if opened { "▼" } else { "▶" }, 12., p.ink).line_height(px(21.)))
                .child(
                    text(label, 14., p.ink)
                        .line_height(px(21.))
                        .whitespace_nowrap()
                        .w(inline_width(window, label, 14., FontWeight::NORMAL)),
                );
            let mut disclosure = vstack().child(summary);
            if opened {
                disclosure = disclosure.w_full().flex_shrink_0().child(
                    transcript_text(&entry.final_transcript, p)
                        .mr(-hanging_space(cx))
                        .line_height(px(21.)),
                );
            }
            if opened {
                revealed = Some(disclosure);
            } else {
                actions = actions.child(disclosure);
            }
        }
        if self.phase == Phase::Retry {
            actions = actions.child(
                button(
                    p,
                    cx,
                    "retry",
                    "Retry dictation",
                    Tone::Secondary,
                    Cmd::Control(CaptureAction::Retry),
                )
                .flex_row_reverse()
                .px(px(12.))
                .child(glyph(Icon::RotateCcw, 16., p.ink)),
            );
        }
        if self.phase.busy() || self.phase == Phase::Retry {
            actions = actions.child(
                button(
                    p,
                    cx,
                    "discard",
                    if self.phase == Phase::Retry {
                        "Discard recording"
                    } else {
                        "Cancel"
                    },
                    Tone::QuietOn(p.panel),
                    Cmd::Control(CaptureAction::Cancel),
                )
                .flex_row_reverse()
                .px(px(12.))
                .child(glyph(Icon::X, 16., p.ink)),
            );
        }
        if self.latest.is_some() || self.phase.busy() || self.phase == Phase::Retry {
            status = status.child(actions);
        }
        if let Some(disclosure) = revealed {
            status = status.child(disclosure);
        }
        let delivered = self.phase == Phase::Idle
            && self.notice.is_none()
            && self.latest.as_ref().is_some_and(|entry| entry.copied == 0);
        card = card.child(stats(
            self.activity
                .summary
                .as_ref()
                .unwrap_or(&Summary::default()),
            p,
            window,
        ));
        if !delivered {
            card = card.child(status);
        }
        if let Some(message) = &self.feedback.dictation {
            let label = "Last dictation notice:";
            let value = format!("{label} {message}");
            let bold = HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            };
            card = card.child(
                div()
                    .id("dictation-notice")
                    .role(Role::Status)
                    .aria_label(value.clone())
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .text_color(p.ink)
                    .child(StyledText::new(value).with_highlights([(0..label.len(), bold)])),
            );
        }
        if self.storage_error {
            card = card.child(
                text(
                    "History wasn’t saved. Check storage permissions.",
                    14.,
                    p.ink,
                )
                .id("history-error")
                .role(Role::Alert),
            );
        }
        let heading = hstack()
            .justify_between()
            .child(title("Latest dictations", p))
            .child(
                button(
                    p,
                    cx,
                    "see-all",
                    "See all",
                    Tone::QuietOn(p.bg),
                    Cmd::Page(Page::History),
                )
                .h(px(32.))
                .w(inline_width(window, "See all", 14., FontWeight::MEDIUM) + px(24.))
                .px(px(12.)),
            );
        let rows =
            if let Some(entries) = self.activity.rows.as_ref().filter(|rows| !rows.is_empty()) {
                vstack().gap(px(12.)).children(
                    entries
                        .iter()
                        .take(HOME_HISTORY_ROWS as usize)
                        .map(|entry| self.history_row(entry, None, cx)),
                )
            } else {
                self.empty_history()
            };
        vstack().gap(px(32.)).child(card).child(heading).child(rows)
    }
    fn correction_button(
        &self,
        entry: &Entry,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = "Remember this correction";
        button(
            self.p,
            cx,
            "remember-correction",
            label,
            Tone::NeutralOn(self.p.panel),
            Cmd::Correct(entry.final_transcript.clone()),
        )
        .h(px(32.))
        .w(inline_width(window, label, 14., FontWeight::MEDIUM) + px(26.))
        .px(px(12.))
    }
    fn details(&self, entry: &Entry) -> Div {
        let p = self.p;
        let mut model = if entry.engine == "local" {
            "Local"
        } else {
            "Cloud"
        }
        .to_owned();
        if !entry.stt_model.is_empty() {
            model.push_str(" · ");
            model.push_str(&entry.stt_model);
        }
        let status = if entry.copied == 1 {
            "Not inserted"
        } else if entry.engine == "local" {
            "Local cleanup"
        } else if entry.refined == 0 {
            "Unrefined · Cloud refinement was skipped or unavailable."
        } else {
            "Cleaned up"
        };
        hstack()
            .items_start()
            .flex_wrap()
            .gap(px(16.))
            .child(note(format!("{} words", entry.word_count), p))
            .child(note(format!("{:.1} seconds", entry.duration_ms / 1000.), p))
            .child(vstack().child(note("Engine", p)).child(note(model, p)))
            .child(
                vstack()
                    .child(note("Language", p))
                    .child(note(language(&entry.language).to_owned(), p)),
            )
            .child(note(status, p))
    }
    fn history_row(
        &self,
        entry: &Entry,
        history_top: Option<Pixels>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        let id = &entry.id;
        let open = self.opened.as_ref() == Some(id);
        let expanded = open && history_top.is_none();
        let timestamp = local_time(entry)
            .map(|d| d.format("%I:%M %P").to_string())
            .unwrap_or_default();
        let copied = self.copied.as_ref() == Some(id);
        let row = TranscriptRow {
            key: format!("actions-{id}").into(),
            history_top,
            time: note(timestamp, p)
                .font_features(figures())
                .pt(px(8.))
                .whitespace_nowrap()
                .flex_shrink_0()
                .w(px(55.44)),
            text: transcript_text(&entry.final_transcript, p)
                .flex_1()
                .pt(px(6.))
                .min_h(px(32.))
                .when(expanded, |d| d.mr(-hanging_space(cx)))
                .when(!expanded, |d| {
                    d.line_clamp(2)
                        .text_ellipsis()
                        .max_h(px(46.))
                        .overflow_hidden()
                }),
            background: if open { p.hover } else { p.panel },
            ring: p.ring,
            keyboard_cues: p.keyboard_cues,
            buttons: [
                Some(
                    icon_button(
                        p,
                        cx,
                        format!("view-{id}"),
                        if open {
                            "Hide dictation details"
                        } else {
                            "Show dictation details"
                        },
                        if open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        Cmd::View(id.clone()),
                    )
                    .aria_expanded(open),
                ),
                self.screen_page().can_copy_transcript().then(|| {
                    icon_button(
                        p,
                        cx,
                        format!("copy-{id}"),
                        if copied { "Copied" } else { "Copy transcript" },
                        if copied { Icon::Check } else { Icon::Copy },
                        Cmd::CopyTranscript(id.clone()),
                    )
                }),
                Some(icon_button(
                    p,
                    cx,
                    format!("delete-{id}"),
                    "Delete dictation",
                    Icon::Trash,
                    delete_cmd(Some(id.clone())),
                )),
            ],
        };
        let target = id.clone();
        vstack()
            .id(SharedString::from(format!("entry-{id}")))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .on_click(cx.listener(move |v, _, w, cx| v.dispatch(Cmd::View(target.clone()), w, cx)))
            .min_h(px(ROW_HEIGHT))
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .rounded(px(10.))
            .flex_shrink_0()
            .bg(if open { p.hover } else { p.panel })
            .child(row)
            .when(expanded, |d| {
                d.child(
                    div()
                        .mt(px(16.))
                        .pt(px(16.))
                        .border_t_1()
                        .border_color(p.border)
                        .child(self.details(entry)),
                )
            })
    }
    fn empty_history(&self) -> Div {
        if self.activity.rows.is_none() {
            return vstack().child(alert(
                "history-failure",
                "History unavailable. Check storage permissions.",
                self.p,
            ));
        }
        text(
            if self.query.is_empty() {
                "Your dictations will appear here"
            } else {
                "No matching dictations"
            },
            14.,
            self.p.quiet,
        )
        .py(px(48.))
    }
    pub(super) fn history_tools(&self, cx: &Context<Self>) -> Div {
        vstack()
            .gap(px(12.))
            .min_w_0()
            .max_w_full()
            .child(note(EXPORT_WARNING, self.p).max_w(px(480.)))
            .child(
                hstack()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(self.export_button(cx))
                    .child(self.delete_all(cx)),
            )
    }
    pub(super) fn history(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let d = &self.cfg.desktop;
        let retention = if !d.history_enabled {
            "History saving is off".into()
        } else if d.history_forever {
            "Kept forever".into()
        } else {
            format!("Kept {} days", d.retention_days)
        };
        let mut tools = hstack()
            .gap(px(12.))
            .relative()
            .child(self.input("query", "Search your dictations").flex_1())
            .child(
                icon_button(
                    p,
                    cx,
                    "history-menu",
                    "History actions",
                    Icon::Ellipsis,
                    Cmd::Expand("history-menu"),
                )
                .track_focus(&self.history_menu_focus)
                .aria_expanded(self.expanded == Some("history-menu"))
                .w(px(40.))
                .h(px(32.)),
            );
        if self.expanded == Some("history-menu") {
            // Outside presses dismiss the popup. A press on its own summary
            // must reach Expand exactly once, even after a resize or scroll.
            let anchor = std::rc::Rc::new(Cell::new(Bounds::default()));
            let rect = anchor.clone();
            tools = tools
                .on_children_prepainted(move |children, _, _| {
                    if let Some(trigger) = children.get(1) {
                        rect.set(*trigger);
                    }
                })
                .child(
                    deferred(
                        vstack()
                            .id("history-actions")
                            .occlude()
                            .absolute()
                            .right_0()
                            .top(px(34.))
                            .w(px(288.))
                            .p(px(12.))
                            .border_1()
                            .border_color(p.border)
                            .rounded(px(10.))
                            .bg(p.popover)
                            .on_mouse_down_out(cx.listener(
                                move |v, event: &MouseDownEvent, _, cx| {
                                    if v.confirm.is_some() || anchor.get().contains(&event.position)
                                    {
                                        return;
                                    }
                                    v.expanded = None;
                                    cx.notify();
                                },
                            ))
                            .child(self.history_tools(cx)),
                    )
                    .with_priority(1),
                );
        }
        let mut page = vstack().gap(px(32.)).child(note(retention, p)).child(tools);
        let Some(entries) = self.activity.rows.as_ref().filter(|rows| !rows.is_empty()) else {
            return page.child(self.empty_history());
        };
        let mut list = vstack().flex_1().gap(px(ROW_GAP));
        // Top padding, title, retention, search and their three gaps.
        let list_top = self.shell.scroll.offset().y + px(32. + 28. + 16. + 36. + 3. * 32.);
        let mut top = list_top + px(if self.shell.width < 768. { 48. } else { 0. });
        let mut current = String::new();
        for entry in entries {
            let day = day_label(entry);
            if day != current {
                let margin = if current.is_empty() {
                    0.
                } else {
                    DAY_GAP - ROW_GAP
                };
                list = list.child(
                    text(day.clone(), 14., p.quiet)
                        .font_weight(FontWeight::MEDIUM)
                        .mt(px(margin)),
                );
                top += px(margin + 20. + ROW_GAP);
                current = day;
            }
            list = list.child(self.history_row(entry, Some(top), cx));
            top += px(ROW_HEIGHT + ROW_GAP);
        }
        if let Some(entry) = entries.iter().find(|e| self.opened.as_ref() == Some(&e.id)) {
            let wide = self.shell.width >= 1024.;
            let sticky = (px(16.) - list_top).max(px(0.));
            let detail = panel(p)
                .id("dictation-details")
                .role(Role::Group)
                .aria_label("Dictation details")
                .track_focus(&self.detail_focus)
                .gap(px(24.))
                .when(wide, |d| d.w(px(280.)).relative().top(sticky))
                .child(
                    hstack()
                        .justify_between()
                        .child(title("Dictation details", p))
                        .child(icon_button(
                            p,
                            cx,
                            "close-details",
                            "Close dictation details",
                            Icon::X,
                            Cmd::View(entry.id.clone()),
                        )),
                )
                .child(
                    vstack()
                        .child(
                            note(
                                local_time(entry)
                                    .map(|d| d.format("%d/%m/%Y, %-I:%M:%S %P").to_string())
                                    .unwrap_or_default(),
                                p,
                            )
                            .h(px(21.))
                            .pt(px(4.)),
                        )
                        .child(transcript_text(&entry.final_transcript, p).mr(-hanging_space(cx))),
                )
                .child(self.details(entry))
                .child(hstack().child(self.correction_button(entry, window, cx)));
            page = page.child(if wide {
                hstack()
                    .items_start()
                    .gap(px(32.))
                    .child(list)
                    .child(detail)
            } else {
                vstack().gap(px(32.)).child(list.flex_none()).child(detail)
            });
        } else {
            page = page.child(list.flex_none());
        }
        if entries.len() == self.limit as usize {
            page = page.child(button(
                p,
                cx,
                "more",
                "Show more",
                Tone::NeutralOn(p.bg),
                Cmd::More,
            ));
        }
        page
    }
    pub(super) fn delete_all(&self, cx: &Context<Self>) -> Stateful<Div> {
        let allowed = self.page != Page::History || self.activity.can_delete_all();
        button(
            self.p,
            cx,
            "clear-history",
            "Delete all",
            if allowed {
                Tone::Quiet
            } else {
                Tone::DisabledQuiet
            },
            delete_cmd(None),
        )
        .when(allowed && self.page == Page::History, |d| {
            d.track_focus(&self.history_delete_focus)
        })
        .px(px(12.))
        .flex_row_reverse()
        .child(glyph(Icon::Trash, 16., self.p.ink))
    }
}
fn delete_cmd(id: Option<String>) -> Cmd {
    Cmd::Ask(
        if id.is_some() {
            "Delete this dictation?"
        } else {
            "Delete all saved dictations?"
        },
        "This permanently deletes local transcripts. Exports and lifetime word totals remain.",
        Box::new(Cmd::Delete(id)),
    )
}

#[cfg(test)]
mod tests {
    use super::{Entry, Page, activity, insertion_help};

    #[test]
    fn only_home_limits_history_to_the_preview() {
        assert_eq!(Page::Home.history_limit(None, 50), 3);
        assert_eq!(Page::Home.history_limit(Some(&Entry::default()), 50), 3);
        assert_eq!(Page::History.history_limit(None, 50), 50);
        assert_eq!(Page::History.history_limit(None, 100), 100);
        assert_eq!(Page::Insights.history_limit(None, 50), 50);
    }

    #[test]
    fn insertion_help_only_suggests_copy_for_current_saved_results() {
        let mut activity = activity::Activity::default();
        let mut entry = Entry {
            id: "last".into(),
            copied: 1,
            ..Default::default()
        };
        assert!(!insertion_help(&entry, &activity).unwrap().contains("Copy"));
        let limit = Page::Home.history_limit(Some(&entry), 50);
        assert_eq!(limit, 50);
        let mut rows = vec![Entry::default(); 3];
        rows.push(entry.clone());
        rows.truncate(limit as usize);
        activity.rows = Some(rows);
        assert!(
            insertion_help(&entry, &activity)
                .unwrap()
                .contains("Copy transcript")
        );
        entry.copied = 0;
        assert!(insertion_help(&entry, &activity).is_none());
        entry.copied = 1;
        activity.begin();
        assert!(!insertion_help(&entry, &activity).unwrap().contains("Copy"));
    }
}
