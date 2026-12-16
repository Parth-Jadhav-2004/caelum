//! The copy affordance is shared by dictations, model paths and the
//! portable setup command. Use the button's existing tab stop for its hint.
use super::*;
use std::{cell::Cell, rc::Rc};

struct Hint {
    focus: FocusHandle,
    hover: bool,
    dismissed: Cell<bool>,
}

#[derive(Clone, Default)]
pub(super) struct CopyHints(Rc<Cell<Option<WeakEntity<Hint>>>>);

impl CopyHints {
    pub(super) fn begin_frame(&self) {
        self.0.set(None);
    }
    pub(super) fn dismiss(&self, cx: &mut App) -> bool {
        let Some(state) = self.0.take().and_then(|hint| hint.upgrade()) else {
            return false;
        };
        state.update(cx, |hint, cx| {
            hint.dismissed.set(true);
            cx.notify();
        });
        true
    }
}

#[derive(IntoElement)]
pub(super) struct CopyButton {
    key: SharedString,
    p: Palette,
    hints: CopyHints,
    button: Stateful<Div>,
}

impl Workspace {
    pub(super) fn copy_button(&self, key: String, value: String, cx: &Context<Self>) -> CopyButton {
        let copied = self.shell.copied.as_ref() == Some(&key);
        let id: SharedString = format!("copy-{key}").into();
        let button = icon_button(
            self.p,
            cx,
            id.clone(),
            if copied { "Copied" } else { "Copy text" },
            if copied { Icon::Check } else { Icon::Copy },
            Cmd::Copy(key, value),
        );
        CopyButton {
            button,
            key: id,
            p: self.p,
            hints: self.shell.copy_hints.clone(),
        }
    }
}

impl CopyButton {
    pub(super) fn with_focus(
        self,
        existing: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let state = window.use_keyed_state(self.key, cx, |_, cx| Hint {
            focus: existing
                .cloned()
                .unwrap_or_else(|| cx.focus_handle().tab_stop(true)),
            hover: false,
            dismissed: Cell::new(false),
        });
        let hint = state.read(cx);
        let focus = existing.unwrap_or(&hint.focus);
        let active = hint.hover || (focus.is_focused(window) && self.p.keyboard_cues);
        if !active {
            hint.dismissed.set(false);
        }
        let visible = active && !hint.dismissed.get() && window.is_window_active();
        if visible {
            self.hints.0.set(Some(state.downgrade()));
        }
        self.button
            .relative()
            .track_focus(focus)
            .on_hover(move |hover, _, cx| {
                state.update(cx, |hint, cx| {
                    hint.hover = *hover;
                    if *hover {
                        hint.dismissed.set(false);
                    }
                    cx.notify();
                });
            })
            .when(visible, |d| d.child(bubble(self.p, window)))
    }
}
impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.with_focus(None, window, cx)
    }
}

fn bubble(p: Palette, window: &Window) -> impl IntoElement {
    let width = home::inline_width(window, "Copy text", 12., FontWeight::NORMAL) + px(24.);
    let arrow = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut path = PathBuilder::fill();
            let at = |x, y| bounds.origin + point(px(x), px(y));
            path.move_to(at(0., 0.));
            path.line_to(at(5., 5.));
            path.curve_to(at(7., 5.), at(6., 6.));
            path.line_to(at(12., 0.));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, p.ink.to_rgb());
            }
        },
    )
    .absolute()
    .w(px(12.))
    .h(px(6.))
    .left(width / 2. - px(6.))
    .bottom(px(-5.));
    // Anchor relative to the 36px trigger. Keep the hint out of the row's
    // flex layout and draw above the scrolling viewport.
    deferred(
        div()
            .absolute()
            .left(px(18.) - width / 2.)
            .bottom(px(46.))
            .w(width)
            .h(px(28.))
            .rounded(px(8.))
            .bg(p.ink)
            .font_weight(FontWeight::NORMAL)
            .flex()
            .items_center()
            .justify_center()
            .child(text("Copy text", 12., p.bg).whitespace_nowrap())
            .child(arrow),
    )
    .with_priority(1)
}
