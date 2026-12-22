//! Installed model actions are anchored to the ellipsis, independently
//! of the variable-width status or Use control that precedes it.
use super::*;
use crate::models::Model;
use std::{cell::Cell, rc::Rc};

pub(super) struct Trigger {
    pub focus: FocusHandle,
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
}
impl Trigger {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            bounds: Default::default(),
        }
    }
}

pub(super) struct Menu {
    id: String,
    index: Option<usize>,
    removable: bool,
}

impl Menu {
    fn navigate(&self, key: &str) -> Option<usize> {
        let last = usize::from(self.removable);
        Some(match key {
            "home" => 0,
            "end" => last,
            "down" => self.index.map_or(0, |n| (n + 1).min(last)),
            "up" => self.index.map_or(last, |n| n.saturating_sub(1)),
            _ => return None,
        })
    }
}

impl Workspace {
    pub(super) fn model_in_use(&self, id: &str) -> bool {
        (self.cfg.stt.engine == "local" || self.cfg.stt.fallback == "local")
            && self.cfg.stt.local_model == id
    }

    pub(super) fn close_model_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.library.menu.take() {
            w.focus(&self.library.radios[&menu.id].trigger.focus, cx);
            cx.notify();
        }
    }
    pub(super) fn toggle_model_menu(
        &mut self,
        id: &str,
        keyboard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library.transferring(id) || self.library.loading.as_deref() == Some(id) {
            return;
        }
        if self.library.menu.as_ref().is_some_and(|m| m.id == id) {
            self.close_model_menu(w, cx);
            return;
        }
        self.library.menu = Some(Menu {
            id: id.to_owned(),
            index: keyboard.then_some(0),
            removable: !self.model_in_use(id),
        });
        w.focus(&self.overlay[if keyboard { 0 } else { 2 }], cx);
        cx.notify();
    }
    fn focus_model_item(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.library.menu
            && menu.index != Some(index)
        {
            menu.index = Some(index);
            w.focus(&self.overlay[index], cx);
            cx.notify();
        }
    }
    pub(super) fn model_menu_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.library.menu.as_ref() else {
            if key == "down"
                && let Some(id) = self
                    .library
                    .radios
                    .iter()
                    .find_map(|(id, r)| r.trigger.focus.is_focused(w).then(|| id.clone()))
            {
                self.toggle_model_menu(&id, true, w, cx);
                return true;
            }
            return false;
        };
        if let Some(index) = menu.navigate(key) {
            self.focus_model_item(index, w, cx);
        } else {
            match key {
                "escape" => self.close_model_menu(w, cx),
                "tab" => {}
                "enter" | "space" => {
                    if let Some(index) = menu.index {
                        let verb = if index == 0 { "verify" } else { "ask-remove" };
                        self.dispatch(Cmd::Model(verb, menu.id.clone()), w, cx);
                    }
                }
                _ => return false,
            }
        }
        true
    }
    pub(super) fn model_menu(&self, m: &Model, cx: &Context<Self>) -> Div {
        let p = self.p;
        let id = &m.id;
        let trigger = &self.library.radios[id].trigger;
        let rect = trigger.bounds.clone();
        let opened = self.library.menu.as_ref().filter(|menu| menu.id == *id);
        let ellipsis = icon_button(
            p,
            cx,
            format!("menu-{id}"),
            &format!("Actions for {}", m.label),
            Icon::Ellipsis,
            Cmd::Model("menu", id.clone()),
        )
        .aria_expanded(opened.is_some())
        .track_focus(&trigger.focus);
        let mut anchor = hstack()
            .flex_shrink_0()
            .on_children_prepainted(move |children, _, _| {
                if let Some(b) = children.first() {
                    rect.set(*b);
                }
            })
            .child(ellipsis);
        if let Some(menu) = opened {
            let bounds = trigger.bounds.get();
            let item = |index: usize, label: &'static str, op: &'static str| {
                let key = id.clone();
                hstack()
                    .id(("model-option", index))
                    .role(Role::MenuItem)
                    .aria_label(label)
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .track_focus(&self.overlay[index])
                    .keyboard_focus(p.keyboard_cues, move |s| s.border_1().border_color(p.ring))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.dispatch(Cmd::Model(op, key.clone()), w, cx)
                    }))
                    .child(text(label, 14., p.ink))
            };
            let popup = vstack()
                .id("model-menu")
                .role(Role::Menu)
                .occlude()
                .track_focus(&self.overlay[2])
                .w(px(128.))
                .bg(p.popover)
                .shadow_md()
                .rounded(px(8.))
                .p(px(4.))
                .border_1()
                .border_color(p.border)
                .on_mouse_down_out(cx.listener(move |v, event: &MouseDownEvent, _, cx| {
                    if !bounds.contains(&event.position) {
                        v.library.menu = None;
                        cx.notify();
                    }
                }))
                .child(item(0, "Check files", "verify"))
                .when(menu.removable, |d| d.child(item(1, "Remove", "ask-remove")));
            anchor = anchor.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopCenter)
                        .attach(bounds, Anchor::BottomCenter)
                        .snap_to_window_with_margin(px(8.))
                        .offset(point(px(0.), px(4.)))
                        .child(popup),
                )
                .with_priority(2),
            );
        }
        anchor
    }
}

#[cfg(test)]
mod tests {
    use super::Menu;
    #[test]
    fn model_actions_start_at_check_and_stop_at_both_ends() {
        let mut menu = Menu {
            id: "test".into(),
            index: None,
            removable: true,
        };
        assert_eq!(menu.navigate("down"), Some(0));
        assert_eq!(menu.navigate("up"), Some(1));
        menu.index = Some(0);
        assert_eq!(menu.navigate("up"), Some(0));
        assert_eq!(menu.navigate("down"), Some(1));
        menu.index = Some(1);
        assert_eq!(menu.navigate("down"), Some(1));
        assert_eq!(menu.navigate("up"), Some(0));
        menu.removable = false;
        menu.index = Some(0);
        assert_eq!(menu.navigate("down"), Some(0));
    }
}
