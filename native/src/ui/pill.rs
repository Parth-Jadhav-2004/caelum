//! A non-activating window only receives level and phase changes. It never
//! receives dictation text, credentials, or an insertion target.
use super::*;
use std::time::Instant;

const WIDTH: f32 = 140.;
const HEIGHT: f32 = 36.;

pub(super) struct Pill {
    phase: Phase,
    level: Level,
    heights: [f32; 13],
    frame: Instant,
    window: Option<AnyWindowHandle>,
    closed: bool,
}

pub(super) fn enabled(profile: &Profile) -> Result<bool> {
    let path = profile.config.join("recording-pill.json");
    match crate::profile::read_private(&path, true)? {
        Some(bytes) => Ok(serde_json::from_slice(&bytes)?),
        None => Ok(true),
    }
}

fn targets(phase: Phase, level: &Level) -> [f32; 13] {
    match phase {
        Phase::Listening => std::array::from_fn(|i| 4. + 20. * level.bars[i + 2].clamp(0., 1.)),
        Phase::Starting => [5.; 13],
        _ => [2.; 13],
    }
}

// Exponential smoothing keeps the same response at different display refresh rates.
fn approach(value: &mut f32, target: f32, dt: f32) -> bool {
    let tau = if target > *value { 0.035 } else { 0.075 };
    *value += (target - *value) * (1. - (-dt / tau).exp());
    if (target - *value).abs() < 0.1 {
        *value = target;
        false
    } else {
        true
    }
}

fn options(cx: &mut App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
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
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = now.duration_since(self.frame).as_secs_f32().min(0.033);
        self.frame = now;
        let mut moving = false;
        for (height, target) in self
            .heights
            .iter_mut()
            .zip(targets(self.phase, &self.level))
        {
            moving |= approach(height, target, dt);
        }
        if moving {
            window.request_animation_frame();
        }
        let active = matches!(self.phase, Phase::Starting | Phase::Listening);
        let base = hstack()
            .id("recording-indicator")
            .role(Role::Status)
            .aria_label(self.phase.label())
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .justify_center()
            .bg(rgb(0x18181b))
            .rounded_full();
        let mut bars = hstack().flex_none().h(px(24.)).gap(px(3.));
        let ink = if active {
            white()
        } else {
            rgb(0x96969f).into()
        };
        for height in self.heights {
            bars = bars.child(div().w(px(2.)).h(px(height)).rounded_full().bg(ink));
        }
        base.child(bars)
    }
}

impl Pill {
    fn create(phase: Phase, level: Level, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            phase,
            level,
            heights: targets(phase, &level),
            frame: Instant::now(),
            window: None,
            closed: false,
        })
    }
    fn attach(entity: Entity<Self>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let closed = entity.update(cx, |state, _| {
            state.window = Some(window.window_handle());
            state.closed
        });
        if closed {
            window.remove_window();
        } else {
            platform::pill(window, WIDTH);
        }
        entity
    }
    fn update(entity: &Entity<Self>, phase: Phase, level: Level, cx: &mut App) {
        entity.update(cx, |state, cx| {
            state.phase = phase;
            state.level = level;
            cx.notify();
        });
    }
}

impl Workspace {
    pub(super) fn sync_pill(&mut self, cx: &mut Context<Self>) {
        if !self.pill_enabled
            || !self.progress.complete
            || self.invalid.is_some()
            || !self.native_shortcut()
        {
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
        let phase = if self.kind == Kind::Dictation {
            self.phase
        } else {
            Phase::Idle
        };
        if let Some(pill) = &self.pill {
            Pill::update(pill, phase, self.level, cx);
            return;
        }
        let entity = Pill::create(phase, self.level, cx);
        self.pill = Some(entity.clone());
        let opts = options(cx);
        cx.open_window(opts, move |window, cx| Pill::attach(entity, window, cx))
            .detach_and_log_err(cx);
    }
}

/// Show synthetic microphone levels without opening any desktop or audio services.
pub fn demo(seconds: f64) {
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(target_os = "linux")]
        if let Err(error) = register_linux_fonts(cx) {
            eprintln!("Could not load indicator fonts: {error}");
            cx.quit();
            return;
        }
        let pill = Pill::create(Phase::Idle, Level::default(), cx);
        let attach = pill.clone();
        let opts = options(cx);
        let open = cx.open_window(opts, move |w, cx| Pill::attach(attach, w, cx));
        cx.spawn(async move |cx| {
            if let Err(error) = open.await {
                eprintln!("Could not display recording indicator: {error}");
                cx.update(|cx| cx.quit());
                return;
            }
            let duration = Duration::from_secs_f64(seconds);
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
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::{Level, Phase, approach, targets};

    #[test]
    fn live_levels_are_continuous_and_ignored_after_release() {
        let mut level = Level::default();
        level.bars[2] = 0.19;
        level.bars[8] = 0.5;
        level.bars[14] = 1.;
        let bars = targets(Phase::Listening, &level);
        assert!((bars[0] - 7.8).abs() < 0.01);
        assert_eq!((bars[6], bars[12]), (14., 24.));
        assert_eq!(
            targets(Phase::Processing, &level),
            targets(Phase::Idle, &Level::default())
        );
    }

    #[test]
    fn smoothing_is_independent_of_refresh_rate_and_settles() {
        let mut fast = 2.;
        let mut slow = 2.;
        for _ in 0..12 {
            approach(&mut fast, 24., 1. / 120.);
        }
        for _ in 0..6 {
            approach(&mut slow, 24., 1. / 60.);
        }
        assert!((fast - slow).abs() < 0.001);
        assert!(slow > 20. && slow < 24.);
        for _ in 0..60 {
            approach(&mut slow, 2., 1. / 60.);
        }
        assert!(!approach(&mut slow, 2., 1. / 60.));
        assert_eq!(slow, 2.);
    }
}
