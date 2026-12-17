//! A non-activating window only receives level and phase changes. It never
//! receives dictation text, credentials, or an insertion target.
use super::*;
use std::time::Instant;

const WIDTH: f32 = 120.;
const HEIGHT: f32 = 36.;
const DOT_WIDTH: f32 = 5.;
const BAR_WIDTH: f32 = 5.;
const START_HEIGHT: f32 = 9.;

fn recording(phase: Phase) -> bool {
    matches!(phase, Phase::Starting | Phase::Listening)
}

pub(super) struct Pill {
    phase: Phase,
    level: Level,
    heights: [f32; 13],
    frame: Instant,
    window: Option<AnyWindowHandle>,
    closed: bool,
    #[cfg(target_os = "linux")]
    placement: Placement,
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
        Phase::Starting => [START_HEIGHT; 13],
        Phase::Listening if !level.has_meter_reading() => [START_HEIGHT; 13],
        Phase::Listening => {
            // The newest 20 ms block is at the right edge of the history.
            let recent = &level.bars[level.bars.len() - 13..];
            std::array::from_fn(|i| DOT_WIDTH + 19. * recent[i].clamp(0., 1.))
        }
        _ => [DOT_WIDTH; 13],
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

#[cfg(target_os = "linux")]
#[derive(Default)]
struct Placement {
    x11: Option<platform::X11Pill>,
    origin: Option<Point<Pixels>>,
    grab: Option<Point<Pixels>>,
    input_dirty: bool,
}

#[cfg(target_os = "linux")]
impl Placement {
    fn clamp(position: Option<Point<Pixels>>, viewport: Size<Pixels>) -> Point<Pixels> {
        let right = (viewport.width - px(WIDTH)).max(px(0.));
        let bottom = (viewport.height - px(HEIGHT)).max(px(0.));
        let p = position.unwrap_or(point(right / 2., bottom - px(24.)));
        point(
            p.x.clamp(px(0.), right).round(),
            p.y.clamp(px(0.), bottom).round(),
        )
    }

    fn draggable(
        &mut self,
        base: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<Pill>,
    ) -> Stateful<Div> {
        let mut origin = Point::default();
        if self.x11.is_none() {
            let viewport = window.viewport_size();
            // The first layer configure replaces a temporary 1x1 drawable.
            if viewport.width >= px(WIDTH) && viewport.height >= px(HEIGHT) {
                origin = Self::clamp(self.origin, viewport);
                if self.input_dirty || self.origin != Some(origin) {
                    self.input_dirty = false;
                    self.origin = Some(origin);
                    let region = std::array::from_fn::<_, 36, _>(|y| {
                        let r = HEIGHT / 2.;
                        let dy = y as f32 + 0.5 - r;
                        let inset = (r - (r * r - dy * dy).sqrt()).round();
                        Bounds::new(
                            origin + point(px(inset), px(y as f32)),
                            size(px(WIDTH - 2. * inset), px(1.)),
                        )
                    });
                    window.set_input_region(Some(&region));
                }
            }
        }
        let entity = cx.weak_entity();
        base.absolute()
            .left(origin.x)
            .top(origin.y)
            .cursor(if self.grab.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pill, event: &MouseDownEvent, _, cx| {
                    pill.placement.grab = Some(event.position - origin);
                    cx.notify();
                }),
            )
            // The implicit compositor grab keeps sending motion outside the pill.
            // Use window listeners so a fast move can't outrun the hitbox.
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        let moving = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase.bubble() {
                                let _ = moving.update(cx, |pill, cx| {
                                    pill.move_pill(event.position, event.dragging(), window, cx);
                                });
                            }
                        });
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase.bubble() && event.button == MouseButton::Left {
                                let _ = entity.update(cx, |pill, cx| {
                                    pill.move_pill(event.position, false, window, cx);
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

#[cfg(target_os = "linux")]
impl Pill {
    fn move_pill(
        &mut self,
        position: Point<Pixels>,
        held: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(offset) = self.placement.grab else {
            return;
        };
        if let Some(x11) = &self.placement.x11 {
            let _ = x11.move_to_pointer(offset, window.scale_factor());
        } else {
            let next = Placement::clamp(Some(position - offset), window.viewport_size());
            if self.placement.origin != Some(next) {
                self.placement.origin = Some(next);
                self.placement.input_dirty = true;
            }
        }
        if !held {
            self.placement.grab = None;
        }
        cx.notify();
    }
}

impl Render for Pill {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "linux")]
        if !recording(self.phase) && self.placement.x11.is_none() {
            // A hidden layer must not intercept clicks in the editor.
            window.set_input_region(Some(&[]));
            self.placement.input_dirty = true;
            return div().into_any_element();
        }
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
            rgb(0xe7e7ea).into()
        };
        let bar_width = if active { BAR_WIDTH } else { DOT_WIDTH };
        for height in self.heights {
            bars = bars.child(div().w(px(bar_width)).h(px(height)).rounded_full().bg(ink));
        }
        #[cfg(target_os = "linux")]
        let base = self.placement.draggable(base, window, _cx);
        base.child(bars).into_any_element()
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
            #[cfg(target_os = "linux")]
            placement: Placement::default(),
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
            #[cfg(windows)]
            platform::pill(window, WIDTH);
            #[cfg(target_os = "linux")]
            entity.update(cx, |state, _| {
                state.placement.x11 = platform::pill(window, WIDTH);
            });
            if !recording(entity.read(cx).phase) {
                platform::pill_visibility(window, false);
            }
        }
        entity
    }
    fn update(entity: &Entity<Self>, phase: Phase, level: Level, cx: &mut App) {
        let changed = entity.update(cx, |state, cx| {
            let changed = recording(state.phase) != recording(phase);
            #[cfg(target_os = "linux")]
            if !recording(phase) {
                state.placement.grab = None;
            }
            // Starting and Listening can arrive before the same render pass.
            // Acknowledge the shortcut immediately, then smooth live audio.
            if phase == Phase::Starting {
                state.heights = targets(phase, &level);
            }
            state.phase = phase;
            state.level = level;
            cx.notify();
            changed.then_some(state.window).flatten()
        });
        if let Some(handle) = changed {
            let _ = handle.update(cx, |_, window, _| {
                platform::pill_visibility(window, recording(phase));
            });
        }
    }
}

impl Workspace {
    pub(super) fn supports_pill(&self) -> bool {
        #[cfg(target_os = "linux")]
        if platform::x11_display() {
            return true;
        }
        self.native_shortcut()
    }

    pub(super) fn sync_pill(&mut self, cx: &mut Context<Self>) {
        if !self.pill_enabled
            || !self.progress.complete
            || self.invalid.is_some()
            || !self.supports_pill()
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
            if recording(phase) || recording(pill.read(cx).phase) {
                Pill::update(pill, phase, self.level, cx);
            }
            return;
        }
        if !recording(phase) {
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
        let pill = Pill::create(Phase::Starting, Level::default(), cx);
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
                let mut level = Level {
                    samples: crate::audio::RATE / 25,
                    ..Level::default()
                };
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

    #[cfg(target_os = "linux")]
    #[test]
    fn drag_starts_above_the_bottom_and_stays_inside_the_work_area() {
        use super::{Placement, point, px, size};
        let area = size(px(1024.), px(768.));
        assert_eq!(Placement::clamp(None, area), point(px(452.), px(708.)));
        let dropped = point(px(300.), px(123.));
        assert_eq!(Placement::clamp(Some(dropped), area), dropped);
        assert_eq!(
            Placement::clamp(Some(point(px(-40.), px(999.))), area),
            point(px(0.), px(732.))
        );
        assert_eq!(
            Placement::clamp(Some(dropped), size(px(160.), px(40.))),
            point(px(40.), px(4.))
        );
    }

    #[test]
    fn pill_only_appears_while_starting_or_listening() {
        assert!(super::recording(Phase::Starting));
        assert!(super::recording(Phase::Listening));
        for phase in [
            Phase::Idle,
            Phase::Processing,
            Phase::Refining,
            Phase::WaitingForFocus,
            Phase::Retry,
            Phase::Paused,
            Phase::Stopped,
        ] {
            assert!(!super::recording(phase));
        }
    }

    #[test]
    fn newest_meter_block_is_visible_without_waiting_for_more_audio() {
        let mut level = Level {
            samples: crate::audio::RATE / 50,
            ..Level::default()
        };
        level.bars[16] = 1.;
        let bars = targets(Phase::Listening, &level);
        assert_eq!(bars[12], 24.);
        assert_eq!(bars[..12], [super::DOT_WIDTH; 12]);
    }

    #[test]
    fn startup_cue_survives_listening_before_the_first_meter_update() {
        let mut level = Level::default();
        let cue = targets(Phase::Starting, &level);
        assert_eq!(targets(Phase::Listening, &level), cue);
        level.samples = crate::audio::RATE / 50 - 1;
        assert_eq!(targets(Phase::Listening, &level), cue);
        level.samples += 1;
        assert_eq!(targets(Phase::Listening, &level), [super::DOT_WIDTH; 13]);
        assert!(cue[0] > super::DOT_WIDTH);
    }

    #[test]
    fn live_levels_are_continuous_and_ignored_after_release() {
        let mut level = Level {
            samples: crate::audio::RATE,
            ..Level::default()
        };
        level.bars[4] = 0.19;
        level.bars[10] = 0.5;
        level.bars[16] = 1.;
        let bars = targets(Phase::Listening, &level);
        assert!((bars[0] - 8.61).abs() < 0.01);
        assert_eq!((bars[6], bars[12]), (14.5, 24.));
        assert_eq!(
            targets(Phase::Processing, &level),
            targets(Phase::Idle, &Level::default())
        );
        assert_eq!(
            targets(Phase::Idle, &Level::default()),
            [super::DOT_WIDTH; 13]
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
