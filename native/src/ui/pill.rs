//! A non-activating window only receives level and phase changes. It never
//! receives dictation text, credentials, or an insertion target.
use super::*;

const HEIGHT: f32 = 36.;

pub(super) struct Pill {
    high_contrast: bool,
    phase: Phase,
    level: Level,
    window: Option<AnyWindowHandle>,
    closed: bool,
}

fn visible(phase: Phase, kind: Kind) -> bool {
    kind == Kind::Dictation && phase.busy()
}

fn bar_heights(level: &Level) -> impl Iterator<Item = f32> {
    // Keep the middle 13 samples of the 17-sample audio history.
    level.bars[2..15]
        .iter()
        .map(|sample| 4. + 2. * (10. * sample.clamp(0., 1.)).floor())
}

fn width(phase: Phase) -> f32 {
    if phase == Phase::Listening {
        140.
    } else {
        184.
    }
}
fn options(phase: Phase, cx: &mut App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(width(phase)), px(HEIGHT)), cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        show: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("caelum-indicator".into()),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    let opts = platform::indicator_options(opts);
    opts
}

impl Render for Pill {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ink = if self.high_contrast {
            white()
        } else {
            rgb(0xededef).into()
        };
        let base = hstack()
            .id("recording-indicator")
            .role(Role::Status)
            .aria_label(self.phase.label())
            .w(px(width(self.phase)))
            .h(px(HEIGHT))
            .justify_center()
            .bg(rgb(0x18181b))
            .text_color(ink)
            .font_family(if cfg!(windows) { "Segoe UI" } else { "Inter" })
            .rounded_full();
        if self.phase != Phase::Listening {
            return base.child(
                text(
                    if self.phase == Phase::Starting {
                        "Starting…"
                    } else {
                        "Transcribing"
                    },
                    14.,
                    ink,
                )
                .font_weight(FontWeight::MEDIUM),
            );
        }
        // The whole window passes pointer events through to the editor. Only
        // the level meter is visible while recording, including in HUD demos.
        let mut bars = hstack().flex_none().h(px(24.)).gap(px(3.));
        for height in bar_heights(&self.level) {
            bars = bars.child(div().w(px(2.)).h(px(height)).bg(white()));
        }
        base.child(bars)
    }
}

impl Pill {
    fn create(phase: Phase, high_contrast: bool, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            phase,
            high_contrast,
            level: Level::default(),
            window: None,
            closed: false,
        })
    }
    fn attach(entity: Entity<Self>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let (closed, phase) = entity.update(cx, |state, _| {
            state.window = Some(window.window_handle());
            (state.closed, state.phase)
        });
        if closed {
            window.remove_window();
        } else {
            platform::pill(window, width(phase));
        }
        entity
    }
    fn update(entity: &Entity<Self>, phase: Phase, level: Level, cx: &mut App) {
        let resize = entity.update(cx, |state, cx| {
            let resize = width(phase) != width(state.phase);
            state.level = level;
            state.phase = phase;
            cx.notify();
            if resize { state.window } else { None }
        });
        if let Some(handle) = resize {
            let _ = handle.update(cx, |_, window, _| platform::pill(window, width(phase)));
        }
    }
}

impl Workspace {
    pub(super) fn sync_pill(&mut self, cx: &mut Context<Self>) {
        if !visible(self.phase, self.kind) || !self.native_shortcut() {
            if let Some(pill) = self.pill.take() {
                let handle = pill.update(cx, |state, _| {
                    state.closed = true;
                    state.window
                });
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
            return;
        }
        if let Some(pill) = &self.pill {
            Pill::update(pill, self.phase, self.level, cx);
            return;
        }
        let entity = Pill::create(self.phase, self.cfg.app.high_contrast, cx);
        self.pill = Some(entity.clone());
        let opts = options(self.phase, cx);
        cx.open_window(opts, move |window, cx| Pill::attach(entity, window, cx))
            .detach_and_log_err(cx);
    }
}

/// Replay the three active states without opening any desktop or audio services.
pub fn demo(seconds: f64, high_contrast: bool) {
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(target_os = "linux")]
        if let Err(error) = register_linux_fonts(cx) {
            eprintln!("Could not load indicator fonts: {error}");
            cx.quit();
            return;
        }
        let pill = Pill::create(Phase::Starting, high_contrast, cx);
        let attach = pill.clone();
        let opts = options(Phase::Starting, cx);
        let open = cx.open_window(opts, move |w, cx| Pill::attach(attach, w, cx));
        cx.spawn(async move |cx| {
            if let Err(error) = open.await {
                eprintln!("Could not display recording indicator: {error}");
                cx.update(|cx| cx.quit());
                return;
            }
            let duration = Duration::from_secs_f64(seconds);
            cx.background_executor().timer(duration).await;
            let start = std::time::Instant::now();
            while start.elapsed() < duration {
                let mut level = Level::default();
                for (i, bar) in level.bars.iter_mut().enumerate() {
                    *bar = (i as f32 * 0.71 + start.elapsed().as_secs_f32() * 8.)
                        .sin()
                        .abs()
                        * 0.8;
                }
                cx.update(|cx| Pill::update(&pill, Phase::Listening, level, cx));
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
            }
            cx.update(|cx| Pill::update(&pill, Phase::Processing, Level::default(), cx));
            cx.background_executor().timer(duration).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::{HEIGHT, Kind, Level, Phase, bar_heights, visible, width};

    #[test]
    fn only_active_dictation_shows_the_pill() {
        for phase in [Phase::Idle, Phase::Paused, Phase::Retry, Phase::Stopped] {
            assert!(!visible(phase, Kind::Dictation));
        }
        for (phase, expected_width) in [
            (Phase::Starting, 184.),
            (Phase::Listening, 140.),
            (Phase::Processing, 184.),
            (Phase::Refining, 184.),
        ] {
            assert!(visible(phase, Kind::Dictation));
            assert!(!visible(phase, Kind::Practice));
            assert!(!visible(phase, Kind::Microphone));
            assert_eq!((width(phase), HEIGHT), (expected_width, 36.));
        }
    }

    #[test]
    fn meter_uses_the_middle_thirteen_samples_in_order() {
        let mut level = Level::default();
        level.bars[..2].fill(1.);
        level.bars[15..].fill(1.);
        level.bars[2] = 0.19;
        level.bars[8] = 0.5;
        level.bars[14] = 1.;
        assert_eq!(
            bar_heights(&level).collect::<Vec<_>>(),
            [6., 4., 4., 4., 4., 4., 14., 4., 4., 4., 4., 4., 24.]
        );
    }
}
