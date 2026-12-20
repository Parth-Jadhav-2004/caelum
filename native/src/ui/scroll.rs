//! The native content viewport is shared by routes, but its position is not.
//! Track the same handle for wheel input, thumb dragging and the detail rail.
use super::*;

pub(super) const GUTTER: f32 = 15.;
const THUMB_MARGIN: f32 = 3.;
const TRACK_INSET: f32 = GUTTER + THUMB_MARGIN;

// Draw the same rounded arrow in both directions. Font triangles have a
// different baseline and width depending on the platform's fallback font.
fn arrow(up: bool, color: Rgba, axis: Axis) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let at = |x: f32, y: f32| {
                let y = if up { y } else { GUTTER - y };
                let x = px(GUTTER / 2. + x);
                bounds.origin
                    + if axis == Axis::Horizontal {
                        point(px(y), x)
                    } else {
                        point(x, px(y))
                    }
            };
            let mut path = PathBuilder::fill();
            path.move_to(at(-3., 12.7));
            path.curve_to(at(-3.7, 11.), at(-4.8, 12.7));
            path.line_to(at(-1., 7.));
            path.curve_to(at(1., 7.), at(0., 5.8));
            path.line_to(at(3.7, 11.));
            path.curve_to(at(3., 12.7), at(4.8, 12.7));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(GUTTER))
}

// A rounded quad snaps its two sides independently, changing the thumb
// width at fractional scales. A round-capped stroke keeps both edges smooth.
fn thumb(top: f32, height: f32, axis: Axis) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = px(GUTTER - 2. * THUMB_MARGIN);
            let radius = width / 2.;
            let start = px(top) - window.pixel_snap(px(top));
            let at = |along: Pixels| {
                bounds.origin
                    + match axis {
                        Axis::Horizontal => point(start + along, radius),
                        Axis::Vertical => point(radius, start + along),
                    }
            };
            let mut path = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: width.into(),
                line_cap: LineCap::Round,
                ..Default::default()
            }));
            path.move_to(at(radius));
            path.line_to(at(px(height) - radius));
            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .size_full()
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Metrics {
    y: f32,
    height: f32,
    max: f32,
}
// A stable right gutter keeps page geometry unchanged. It only masks the
// overflow and shortens the bottom rail while the vertical thumb is visible.
fn reserved_corner(handle: &ScrollHandle) -> Pixels {
    if handle.max_offset().y >= px(0.5) {
        px(GUTTER)
    } else {
        px(0.)
    }
}

// A control can end under the stable right gutter. Keep the last few
// pixels reachable with horizontal input, but only paint a bottom track
// when the overflow reaches the outer edge. Round the trailing edge
// outwards so a fractionally scaled final column still counts.
fn show_bottom_rail(required: Pixels, width: Pixels, corner: Pixels) -> bool {
    required > width + px(0.5) && (required - corner).ceil() >= width.round()
}

impl Metrics {
    fn read(handle: &ScrollHandle, axis: Axis) -> Self {
        let bounds = handle.bounds().size;
        let (position, length, limit) = match axis {
            Axis::Horizontal => (
                handle.offset().x,
                bounds.width - reserved_corner(handle),
                handle.max_offset().x,
            ),
            Axis::Vertical => (handle.offset().y, bounds.height, handle.max_offset().y),
        };
        Self {
            y: -f32::from(position),
            height: length.into(),
            max: limit.into(),
        }
    }
    fn track(self) -> f32 {
        (self.height - 2. * TRACK_INSET).max(1.)
    }
    fn thumb(self) -> (f32, f32) {
        let track = self.track();
        let height = (track * self.height / (self.max + self.height).max(1.))
            .max(20.)
            .min(track);
        let scale = (track - height) / self.max.max(1.);
        (TRACK_INSET + self.y * scale, height)
    }
    fn set(self, handle: &ScrollHandle, axis: Axis, value: f32) {
        let value = px(-value.clamp(0., self.max.max(0.)));
        let mut offset = handle.offset();
        match axis {
            Axis::Horizontal => offset.x = value,
            Axis::Vertical => offset.y = value,
        }
        handle.set_offset(offset);
    }
}

// Dispatch from the newly focused node, so GPUI chooses the containing viewport.
// Only a keyboard move requests this. A focused control must not pin wheel scroll.
#[derive(Clone, Default, PartialEq, gpui::Action)]
#[action(namespace = caelum, no_register, no_json)]
struct RevealFocus {
    target: std::cell::Cell<Option<Bounds<Pixels>>>,
}

pub(super) fn reveal_focus(w: &mut Window, cx: &mut App) {
    w.dispatch_action(Box::<RevealFocus>::default(), cx);
}

pub(super) trait FocusTarget {
    fn focus_target(self) -> Self;
}

impl FocusTarget for Div {
    fn focus_target(self) -> Self {
        // Use live child geometry for both native controls and composite inputs.
        // This adds no layout element, hit box or tab stop.
        let measured = std::rc::Rc::new(std::cell::Cell::new(None));
        let target = measured.clone();
        self.on_children_prepainted(move |children, _, _| {
            measured.set(children.into_iter().reduce(|a, b| a.union(&b)));
        })
        .on_action(move |request: &RevealFocus, _, cx| {
            if request.target.get().is_none() {
                request.target.set(target.get());
            }
            cx.propagate();
        })
    }
}

fn reveal_delta(start: Pixels, end: Pixels, lo: Pixels, hi: Pixels, margin: Pixels) -> Pixels {
    // Leave room for the focus ring and neighboring labels. Do not scroll a
    // visible control merely to center it or oscillate on oversized children.
    let room = (hi - lo - (end - start)).max(px(0.));
    let edge = px(12.).min(room / 2.);
    let inset = margin.min(room / 2.);
    if start < lo + edge {
        lo + inset - start
    } else if end > hi - edge && end - start < hi - lo {
        hi - inset - end
    } else {
        px(0.)
    }
}

pub(super) trait FocusViewport {
    fn focus_viewport(self, handle: &ScrollHandle) -> Self;
}

impl FocusViewport for Stateful<Div> {
    fn focus_viewport(self, handle: &ScrollHandle) -> Self {
        let scroll = handle.clone();
        self.track_scroll(handle)
            .on_action(move |request: &RevealFocus, w, _| {
                let Some(rect) = request.target.get() else {
                    return;
                };
                let view = scroll.bounds();
                let max = scroll.max_offset();
                let offset = scroll.offset();
                let new_x = offset.x
                    + reveal_delta(
                        rect.left(),
                        rect.right(),
                        view.left(),
                        view.right(),
                        px(24.),
                    );
                let new_y = offset.y
                    + reveal_delta(
                        rect.top(),
                        rect.bottom(),
                        view.top(),
                        view.bottom(),
                        px(72.),
                    );
                let next = point(new_x.clamp(-max.x, px(0.)), new_y.clamp(-max.y, px(0.)));
                if offset != next {
                    scroll.set_offset(next);
                    w.refresh();
                }
            })
    }
}

impl Workspace {
    pub(super) fn reset_scroll(&mut self) {
        self.shell.scroll = ScrollHandle::new();
        self.shell.content_right.set(px(0.));
        self.shell.drag = None;
    }
    pub(super) fn drag_scroll(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((axis, start, offset)) = self.shell.drag {
            if e.pressed_button != Some(MouseButton::Left) {
                self.shell.drag = None;
                return;
            }
            let h = &self.shell.scroll;
            let m = Metrics::read(h, axis);
            let (_, height) = m.thumb();
            let scale = m.max / (m.track() - height).max(1.);
            let position = if axis == Axis::Vertical {
                e.position.y
            } else {
                e.position.x
            };
            m.set(h, axis, offset + f32::from(position - start) * scale);
            cx.notify();
        }
    }
    pub(super) fn measure_control(&self, control: Div) -> Div {
        let extent = self.shell.content_right.clone();
        let scroll = self.shell.scroll.clone();
        control.on_children_prepainted(move |children, _, _| {
            let bounds = scroll.bounds();
            for child in children {
                let right =
                    child.right() - bounds.left() - scroll.offset().x + reserved_corner(&scroll);
                if right > bounds.size.width + px(0.5) {
                    extent.set(extent.get().max(right));
                }
            }
        })
    }
    pub(super) fn viewport(&self, content: impl IntoElement, cx: &Context<Self>) -> Div {
        let handle = self.shell.scroll.clone();
        let vertical = Metrics::read(&handle, Axis::Vertical);
        let horizontal = Metrics::read(&handle, Axis::Horizontal);
        let measured = self.shell.content_right.clone();
        let required = measured.replace(px(0.));
        let overflow = required > px(0.);
        let bottom_rail = show_bottom_rail(
            required,
            handle.bounds().size.width,
            reserved_corner(&handle),
        );
        let weak = cx.weak_entity();
        let viewport = vstack()
            .min_h_0()
            .flex_1()
            .w_full()
            .on_children_prepainted(move |_, w, _| {
                // Repaint only when the scroll range or offset actually changed.
                if vertical != Metrics::read(&handle, Axis::Vertical)
                    || horizontal != Metrics::read(&handle, Axis::Horizontal)
                    || required != measured.get()
                {
                    let weak = weak.clone();
                    w.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .id("content-scroll")
            .overflow_y_scroll()
            .when(overflow, |v| v.overflow_x_scroll())
            .focus_viewport(&self.shell.scroll)
            .child(
                vstack()
                    .w_full()
                    .items_center()
                    .flex_shrink_0()
                    .pr(px(GUTTER))
                    .child(content),
            )
            // The ScrollHandle measures direct children. A zero-height extent
            // lets an overflowing Settings control scroll without widening the
            // other rows or changing their word wrap.
            .when(overflow, |v| {
                v.child(div().w(required).h_0().flex_shrink_0())
            });
        let mut root = vstack()
            .relative()
            .min_h_0()
            .flex_1()
            .w_full()
            .child(viewport);
        if bottom_rail {
            root = root.child(hstack().h(px(GUTTER)).flex_shrink_0())
        }
        for (axis, m) in [(Axis::Vertical, vertical), (Axis::Horizontal, horizontal)] {
            if (axis == Axis::Vertical || bottom_rail)
                && m.max >= 0.5
                && m.height >= 2. * TRACK_INSET
            {
                root = root.child(self.scrollbar(axis, m, bottom_rail, cx));
            }
        }
        root
    }

    fn scrollbar(
        &self,
        axis: Axis,
        m: Metrics,
        bottom_rail: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let track = if self.p.dark {
            rgb(0x2c2c2c)
        } else {
            rgb(0xfcfcfc)
        };
        let color = if self.p.dark {
            rgb(0x9f9f9f)
        } else {
            rgb(0x8b8b8b)
        };
        let (top, height) = m.thumb();
        let (bar, handle, label) = match axis {
            Axis::Vertical => (
                vstack()
                    .id("scrollbar")
                    .right_0()
                    .top_0()
                    .bottom(px(if bottom_rail { GUTTER } else { 0. }))
                    .w(px(GUTTER)),
                div()
                    .top(px(top))
                    .h(px(height))
                    .left(px(THUMB_MARGIN))
                    .right(px(THUMB_MARGIN)),
                "Page scroll",
            ),
            Axis::Horizontal => (
                hstack()
                    .id("horizontal-scrollbar")
                    .bottom_0()
                    .left_0()
                    .right(reserved_corner(&self.shell.scroll))
                    .h(px(GUTTER)),
                div()
                    .left(px(top))
                    .w(px(height))
                    .top(px(THUMB_MARGIN))
                    .bottom(px(THUMB_MARGIN)),
                "Horizontal page scroll",
            ),
        };
        bar.absolute()
            .bg(track)
            .role(Role::ScrollBar)
            .aria_label(label)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(f64::from(m.max))
            .aria_numeric_value(f64::from(m.y))
            .justify_between()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    let h = &v.shell.scroll;
                    let (position, origin) = match axis {
                        Axis::Horizontal => (e.position.x, h.bounds().left()),
                        Axis::Vertical => (e.position.y, h.bounds().top()),
                    };
                    let y = f32::from(position - origin);
                    let delta = if y < GUTTER {
                        -40.
                    } else if y > m.height - GUTTER {
                        40.
                    } else if y < top {
                        -m.height
                    } else if y > top + height {
                        m.height
                    } else {
                        v.shell.drag = Some((axis, position, m.y));
                        0.
                    };
                    m.set(h, axis, m.y + delta);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(move |v, e: &ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(20.));
                let delta = if axis == Axis::Horizontal && delta.x != px(0.) {
                    delta.x
                } else {
                    delta.y
                };
                m.set(&v.shell.scroll, axis, m.y - f32::from(delta));
                cx.stop_propagation();
                cx.notify();
            }))
            .child(arrow(true, color, axis))
            .child(arrow(false, color, axis))
            .child(
                handle
                    .absolute()
                    .text_color(color)
                    .hover(|d| d.text_color(rgb(0xb5b5b5)))
                    .child(thumb(top, height, axis)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{GUTTER, Metrics, TRACK_INSET, px, show_bottom_rail};

    #[test]
    fn keyboard_reveals_both_edges_without_recentering_visible_rows() {
        let reveal = |a, b| super::reveal_delta(px(a), px(b), px(48.), px(480.), px(72.));
        assert_eq!(reveal(60., 96.), px(0.));
        assert_eq!(reveal(421., 457.), px(0.));
        assert_eq!(reveal(-44., -8.), px(164.));
        assert_eq!(reveal(472., 508.), px(-100.));
        assert_eq!(reveal(548., 584.), px(-176.));
        assert_eq!(reveal(48., 720.), px(0.));
        assert_eq!(reveal(47., 475.), px(3.));
    }

    #[test]
    fn horizontal_travel_under_the_right_gutter_does_not_shorten_the_viewport() {
        let width = px(528.);
        let gutter = px(GUTTER);
        for corner in [px(0.), gutter] {
            assert!(!show_bottom_rail(px(524.) + corner, width, corner));
            assert_eq!(
                show_bottom_rail(width + corner, width, corner),
                corner > px(0.)
            );
            assert!(show_bottom_rail(px(718.) + corner, width, corner));
        }
        assert!(show_bottom_rail(px(717.6) + gutter, px(718.), gutter));
        assert!(!show_bottom_rail(px(717.6) + gutter, px(719.), gutter));
    }
    #[test]
    fn scrollbar_endpoints_keep_the_thumb_between_the_arrows() {
        for max in [1., 120., 2400., 50000.] {
            let mut m = Metrics {
                height: 480.,
                max,
                y: 0.,
            };
            let (top, h) = m.thumb();
            assert_eq!(top, TRACK_INSET);
            assert!(h >= 20.);
            m.y = max;
            assert!((m.thumb().0 + h + TRACK_INSET - m.height).abs() < 0.01);
        }
    }
}
