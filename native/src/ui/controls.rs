use super::*;

#[derive(Clone)]
pub(super) struct Menu {
    pub key: &'static str,
    options: Vec<(String, String)>,
    selected: usize,
    keyboard: bool,
    scroll: ScrollHandle,
}

impl Menu {
    // A scan can finish after the user has started navigating the menu.
    fn refresh_options(&mut self, options: Vec<(String, String)>) -> bool {
        let highlighted = &self.options[self.selected].0;
        let Some(index) = options.iter().position(|(id, _)| id == highlighted) else {
            return false;
        };
        self.options = options;
        self.selected = index;
        self.scroll.scroll_to_item(index);
        true
    }
}

pub(super) fn format_hotkey(value: &str) -> String {
    let mut keys: Vec<_> = value.split('+').map(str::trim).collect();
    // Earlier captures saved the platform modifier first.
    if keys.starts_with(&["SUPER", "CTRL"]) {
        keys.swap(0, 1);
    }
    if !cfg!(windows) {
        return keys.join(" + ");
    }
    keys.into_iter()
        .map(|v| match v {
            "CTRL" => "Ctrl",
            "SUPER" => "Win",
            "SHIFT" => "Shift",
            "ALT" => "Alt",
            "SPACE" => "Space",
            s => s,
        })
        .collect::<Vec<_>>()
        .join(" + ")
}
fn modifiers(m: &Modifiers) -> Vec<String> {
    [
        (m.control, "CTRL"),
        (m.platform, "SUPER"),
        (m.alt, "ALT"),
        (m.shift, "SHIFT"),
    ]
    .into_iter()
    .filter(|(yes, _)| *yes)
    .map(|(_, s)| s.to_owned())
    .collect()
}

fn shortcut_keys(key: &str, held: &Modifiers) -> Option<Vec<String>> {
    let mut keys = modifiers(held);
    if keys.is_empty() || matches!(key, "control" | "alt" | "shift" | "platform" | "super") {
        return None;
    }
    keys.push(if key == " " {
        "SPACE".into()
    } else {
        key.to_uppercase()
    });
    Some(keys)
}

// Keep words intact in narrow columns. GPUI snaps each flex item and gap to
// device pixels before wrapping. Measure cumulative advances so rounding one
// word doesn't shift all the words after it or change a line break.
#[derive(IntoElement)]
struct SettingText {
    value: String,
    size: f32,
    weight: FontWeight,
    color: Hsla,
}
impl RenderOnce for SettingText {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let scale = window.scale_factor();
        let width = |s: &str| home::inline_width(window, s, self.size, self.weight);
        let space = width(" ");
        let gap = (space * scale).round() / scale;
        let mut advance = px(0.);
        let mut left = px(0.);
        hstack()
            .min_w_0()
            .flex_wrap()
            .font_weight(self.weight)
            .gap_x(gap)
            .children(self.value.split_whitespace().map(|word| {
                advance += width(word);
                // A fractional trailing advance does not need another pixel.
                let right = (advance * scale).floor() / scale;
                let span = right - left;
                left = right + gap;
                advance += space;
                text(word.to_owned(), self.size, self.color)
                    .w(span)
                    .whitespace_nowrap()
                    .flex_shrink_0()
            }))
    }
}

impl Workspace {
    pub(super) fn setting(
        &self,
        label: &str,
        detail: &str,
        control: impl IntoElement,
        last: bool,
    ) -> Div {
        let p = self.p;
        let stacked =
            self.shell.width < 640. || (self.page == Page::Settings && self.compact_settings());
        // The controls range from a switch to a whole row of actions. Let a
        // row wrap before the text column gets too narrow to read, and keep
        // the same keyboard focus order on either side of that break.
        let label_width = if detail.is_empty() { 136. } else { 176. };
        let info = vstack()
            .min_w_0()
            .py(px(4.))
            .gap(px(2.))
            .when(!stacked, |d| d.flex_1().min_w(px(label_width)))
            .child(SettingText {
                value: label.into(),
                size: 14.,
                weight: FontWeight::MEDIUM,
                color: p.ink,
            })
            .when(!detail.is_empty(), |d| {
                d.child(vstack().max_w(px(448.)).child(SettingText {
                    value: detail.into(),
                    size: 14.,
                    weight: FontWeight::NORMAL,
                    color: p.quiet,
                }))
            });
        let controls = self.measure_control(
            vstack()
                .max_w_full()
                .flex_shrink_0()
                .when(stacked, |d| d.w_full().items_start())
                .child(control),
        );
        let row = if stacked {
            vstack().gap(px(3.)).pb(px(8.))
        } else {
            hstack().flex_wrap().gap_x(px(16.)).gap_y(px(4.)).pb(px(4.))
        };
        row.flex_shrink_0()
            .w_full()
            .min_h(px(42.))
            .pt(px(3.))
            .when(!last, |d| d.border_b_1().border_color(p.border))
            .child(info)
            .child(controls)
    }
    pub(super) fn dropdown(
        &self,
        key: &'static str,
        label: &str,
        value: &str,
        options: &[(&str, &str)],
        cx: &Context<Self>,
    ) -> Div {
        self.select(
            key,
            label,
            value,
            options.iter().map(|&(k, v)| (k.into(), v.into())).collect(),
            cx,
        )
    }
    fn select(
        &self,
        key: &'static str,
        label: &str,
        value: &str,
        options: Vec<(String, String)>,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let selected = options.iter().position(|(id, _)| id == value);
        let name = selected
            .map(|i| options[i].1.clone())
            .unwrap_or_else(|| value.to_owned());
        let menu = self.shell.menu.as_ref().filter(|m| m.key == key);
        let mic = key == "mic";
        let full = self.shell.width < 640.
            || (self.page == Page::Settings
                && self.progress.complete
                && !self.shell.manage_keys
                && self.compact_settings());
        let mut root = vstack()
            .relative()
            .min_w_0()
            .max_w_full()
            .when(mic, |d| d.max_w(px(288.)))
            .when(full, |d| d.w_full())
            .when(!mic && !full, |d| d.w(px(224.)));
        let active = selected.unwrap_or(0);
        let next = Menu {
            key,
            selected: active,
            keyboard: false,
            scroll: ScrollHandle::new(),
            options,
        };
        let trigger = hstack()
            .focus_target()
            .id(SharedString::from(format!("select-{key}")))
            .role(Role::ComboBox)
            .aria_label(label.to_owned())
            .aria_expanded(menu.is_some())
            .aria_value(name.clone())
            .tab_index(0)
            .gap(px(8.))
            .h(px(36.))
            .px(px(12.))
            .border_1()
            .border_color(p.input)
            .rounded(px(8.))
            .cursor_pointer()
            .justify_between()
            .text_color(p.ink)
            .when(p.dark, |d| d.bg(p.field_fill()))
            .when(p.dark, |d| d.hover(move |s| s.bg(p.input.opacity(0.5))))
            .keyboard_focus(p.keyboard_cues, move |s| {
                // GPUI paints a shadow under the entire control. Composite the
                // usual input fill first so only the outside ring remains.
                let fill = if p.dark { p.field_fill() } else { p.bg };
                s.bg(fill).border_color(p.ring).shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(0.), p.ring.opacity(0.5)).spread_radius(px(3.)),
                ])
            })
            .when(mic, |d| d.child(glyph(Icon::Mic, 16., p.quiet)))
            .child(text(name, 14., p.ink).truncate().when(!mic, |d| d.flex_1()))
            .child(glyph(Icon::ChevronDown, 16., p.quiet.opacity(0.5)))
            .on_click(cx.listener(move |v, event: &ClickEvent, w, cx| {
                let mut menu = next.clone();
                menu.keyboard = matches!(event, ClickEvent::Keyboard(_));
                menu.scroll.scroll_to_item(menu.selected);
                v.dispatch(Cmd::Menu(menu), w, cx)
            }));
        root = root.child(trigger);
        if let Some(menu) = menu {
            let mut choices = vstack()
                .id("menu-popup")
                .role(Role::ListBox)
                .aria_label(label.to_owned())
                .occlude()
                .min_w(px(224.))
                .max_w(px(340.))
                .max_h(px(255.))
                .overflow_y_scroll()
                .track_scroll(&menu.scroll)
                .bg(p.popover)
                .border_1()
                .border_color(p.border)
                .shadow_md()
                .rounded(px(8.))
                .p(px(4.))
                .on_mouse_down_out(cx.listener(|v, _, _, cx| {
                    v.shell.menu = None;
                    cx.notify();
                }));
            for (i, (id, name)) in menu.options.iter().enumerate() {
                let selected = id == value;
                let choice = id.clone();
                let item = hstack()
                    .id(("menu-option", i))
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(selected)
                    .h(px(32.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .px(px(8.))
                    .gap(px(8.))
                    .cursor_pointer()
                    .when(menu.keyboard && menu.selected == i, |d| d.bg(p.hover))
                    .when(!menu.keyboard, |d| d.hover(move |s| s.bg(p.hover)))
                    .on_mouse_move(cx.listener(move |v, _, _, cx| {
                        if let Some(menu) = v.shell.menu.as_mut().filter(|m| m.key == key)
                            && (menu.keyboard || menu.selected != i)
                        {
                            menu.keyboard = false;
                            menu.selected = i;
                            cx.notify();
                        }
                    }))
                    .child(text(name.clone(), 14., p.ink).flex_1().truncate())
                    .when(selected, |d| d.child(glyph(Icon::Check, 16., p.quiet)))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.dispatch(Cmd::Choose(key, choice.clone()), w, cx)
                    }));
                choices = choices.child(item);
            }
            root = root.child(
                deferred(
                    anchored()
                        .snap_to_window_with_margin(px(8.))
                        .offset(point(px(0.), px(-3. - 32. * (active as f32))))
                        .child(choices),
                )
                .with_priority(3),
            );
        }
        root
    }
    pub(super) fn microphone_label(&self, default: &str) -> String {
        match &self.cfg.app.microphone {
            Some(Microphone::Name(name)) => self
                .devices
                .iter()
                .find(|d| d.id == *name)
                .map_or_else(|| name.clone(), |d| d.label.clone()),
            Some(Microphone::Id(_)) if cfg!(windows) => "Reselect microphone".into(),
            Some(Microphone::Id(id)) => id.to_string(),
            None => default.into(),
        }
    }
    fn microphone_options(&self) -> (String, Vec<(String, String)>) {
        let mut options = vec![(String::new(), "System default".to_string())];
        options.extend(self.devices.iter().map(|d| (d.id.clone(), d.label.clone())));
        let value = match &self.draft.app.microphone {
            Some(Microphone::Name(name)) => name.clone(),
            Some(Microphone::Id(_)) if cfg!(windows) => {
                return ("Reselect microphone".into(), options);
            }
            Some(Microphone::Id(value)) => value.to_string(),
            None => String::new(),
        };
        if !options.iter().any(|(v, _)| v == &value) {
            options.push((value.clone(), format!("{value} (configured, not detected)")));
        }
        (value, options)
    }
    pub(super) fn update_devices(&mut self, devices: Vec<audio::InputDevice>) {
        self.devices = devices;
        let (_, options) = self.microphone_options();
        if let Some(menu) = &mut self.shell.menu
            && menu.key == "mic"
            && !menu.refresh_options(options)
        {
            self.shell.menu = None;
        }
    }
    pub(super) fn microphone_select(&self, cx: &Context<Self>) -> Div {
        let (value, options) = self.microphone_options();
        self.select("mic", "Microphone", &value, options, cx)
    }
    pub(super) fn shortcut_button(&self, large: bool, cx: &Context<Self>) -> Stateful<Div> {
        self.mode_button(false, large, cx)
    }
    pub(super) fn mode_button(
        &self,
        alternate: bool,
        large: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let capture = self
            .shell
            .shortcut
            .as_ref()
            .filter(|_| self.shell.alternate == alternate);
        let label = if let Some(held) = capture {
            if held.is_empty() {
                "Press keys… Esc cancels".into()
            } else {
                format_hotkey(&held.join(" + "))
            }
        } else if !alternate {
            format_hotkey(&self.value("hotkey", cx))
        } else if self.draft.app.alternate_hotkey.is_empty() {
            "Set shortcut".into()
        } else {
            format_hotkey(&self.draft.app.alternate_hotkey)
        };
        let keys = (self.page == Page::Settings || !self.progress.complete)
            && capture.map_or(
                !alternate || !self.draft.app.alternate_hotkey.is_empty(),
                |held| !held.is_empty(),
            );
        button(
            self.p,
            cx,
            if alternate {
                "alternate-capture"
            } else {
                "shortcut-capture"
            },
            if keys { "" } else { label.as_str() }.to_owned(),
            if keys {
                Tone::Quiet
            } else {
                Tone::NeutralOn(self.p.bg)
            },
            if alternate {
                Cmd::ListenAlternate
            } else {
                Cmd::ListenShortcut
            },
        )
        .when(keys, |d| {
            d.px_0().gap_0().child(keycaps(&label, self.p, false))
        })
        .aria_label(
            if alternate != (self.draft.app.recording_mode == "toggle") {
                "Toggle recording"
            } else {
                "Push to talk"
            },
        )
        .font_family(if cfg!(windows) {
            "Consolas"
        } else {
            "monospace"
        })
        .text_size(px(if large { 20. } else { 14. }))
        .h(px(if large { 48. } else { 36. }))
        .on_mouse_down_out(cx.listener(move |v, _, _, cx| {
            if v.shell.alternate == alternate && v.shell.shortcut.is_some() {
                v.end_edit();
                cx.notify();
            }
        }))
    }
    pub(super) fn end_edit(&mut self) {
        if self.shell.shortcut.take().is_some() {
            self.control.send(CaptureAction::TestShortcut(false));
        }
    }
    fn set_shortcut(&mut self, keys: Vec<String>, w: &mut Window, cx: &mut Context<Self>) {
        self.end_edit();
        if keys.len() < 2 {
            return;
        }
        self.dispatch(
            Cmd::Choose(
                if self.shell.alternate {
                    "alternate"
                } else {
                    "shortcut"
                },
                keys.join(" + "),
            ),
            w,
            cx,
        );
    }
    pub(super) fn modifier_change(
        &mut self,
        event: &ModifiersChangedEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(held) = self.shell.shortcut.as_mut() else {
            return;
        };
        let keys = modifiers(&event.modifiers);
        if held.len() >= 2 && keys.len() < held.len() {
            let result = held.clone();
            self.set_shortcut(result, w, cx);
        } else {
            *held = keys;
            cx.notify();
        }
    }
    pub(super) fn controls_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = e.keystroke.key.as_str();
        if self.shell.shortcut.is_some() {
            if self.shell.alternate && key == "backspace" {
                self.end_edit();
                self.dispatch(Cmd::Choose("alternate", String::new()), w, cx);
                return true;
            }
            if matches!(key, "escape" | "tab") {
                self.end_edit();
                cx.notify();
                return key != "tab";
            }
            if let Some(keys) = shortcut_keys(key, &e.keystroke.modifiers) {
                self.set_shortcut(keys, w, cx);
            }
            return true;
        }
        if let Some(menu) = &mut self.shell.menu {
            let len = menu.options.len().max(1);
            if matches!(key, "up" | "down" | "home" | "end") {
                menu.keyboard = true;
            }
            match key {
                "up" => menu.selected = (menu.selected + len - 1) % len,
                "down" => menu.selected = (menu.selected + 1) % len,
                "home" => menu.selected = 0,
                "end" => menu.selected = len - 1,
                "enter" | "space" => {
                    let cmd = Cmd::Choose(menu.key, menu.options[menu.selected].0.clone());
                    self.dispatch(cmd, w, cx);
                }
                "tab" | "escape" => self.shell.menu = None,
                _ => return false,
            }
            if let Some(menu) = &self.shell.menu {
                menu.scroll.scroll_to_item(menu.selected);
            }
            cx.notify();
            return true;
        }
        if key == "enter" && !e.is_held {
            let focus = |id: &str| self.fields[id].read(cx).focus_handle(cx).is_focused(w);
            let cmd = if self.shell.correction.is_some() {
                return false;
            } else if focus("word") {
                Cmd::AddWords
            } else if focus("heard") || focus("replacement") {
                Cmd::AddRule
            } else {
                return false;
            };
            self.dispatch(cmd, w, cx);
            return true;
        }
        false
    }
    pub(super) fn mic_meter(&self) -> Stateful<Div> {
        let p = self.p;
        let level = self
            .level
            .bars
            .iter()
            .copied()
            .fold(0f32, f32::max)
            .clamp(0., 1.);
        div()
            .id("microphone-level")
            .role(Role::Meter)
            .aria_label("Microphone level")
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .aria_numeric_value((level * 100.).round() as f64)
            .h(px(12.))
            .w_full()
            .rounded_full()
            .bg(p.hover)
            .child(div().h_full().w(relative(level)).bg(p.ink).rounded_full())
    }
    pub(super) fn mic_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let listening = self.kind == Kind::Microphone && self.phase.busy();
        let message = if listening {
            "Listening…".into()
        } else if self.shell.mic_passed {
            "We hear you ✓".into()
        } else {
            self.notice
                .as_ref()
                .map(|(s, _)| s.clone())
                .unwrap_or_else(|| "Stopped".into())
        };
        let microphone = self.microphone_label("System microphone");
        shell::dialog(p, "Test your microphone")
            .max_w(px(384.))
            .on_mouse_down_out(cx.listener(|v, _, w, cx| v.dispatch(Cmd::CloseMic, w, cx)))
            .child(
                vstack()
                    .gap(px(8.))
                    .child(strong("Test your microphone", 20., p.ink).line_height(px(20.)))
                    .child(text("Say a few words.", 14., p.quiet)),
            )
            .child(text(microphone, 14., p.ink).font_weight(FontWeight::MEDIUM))
            .child(self.mic_meter())
            .child(note(message, p).min_h(px(20.)))
            .child(
                hstack()
                    .justify_end()
                    .gap(px(8.))
                    .child(if listening {
                        InlineButton::plain(
                            button(
                                p,
                                cx,
                                "stop-test",
                                "Stop",
                                Tone::Quiet,
                                Cmd::Control(CaptureAction::Cancel),
                            )
                            .track_focus(&self.overlay[0]),
                            "Stop",
                        )
                    } else {
                        InlineButton::plain(
                            button(p, cx, "again", "Test again", Tone::Quiet, Cmd::TestMic)
                                .track_focus(&self.overlay[0]),
                            "Test again",
                        )
                    })
                    .child(InlineButton::plain(
                        button(p, cx, "close-test", "Close", Tone::Secondary, Cmd::CloseMic)
                            .track_focus(&self.overlay[1]),
                        "Close",
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Menu, Modifiers, ScrollHandle, modifiers, shortcut_keys};

    #[test]
    fn microphone_refresh_keeps_keyboard_selection_by_device_id() {
        let option = |id: &str| (id.to_owned(), id.to_owned());
        let mut menu = Menu {
            key: "mic",
            options: vec![option(""), option("usb")],
            selected: 1,
            keyboard: true,
            scroll: ScrollHandle::new(),
        };
        assert!(menu.refresh_options(vec![option(""), option("new"), option("usb")]));
        assert_eq!(menu.selected, 2);
        assert!(!menu.refresh_options(vec![option(""), option("new")]));
    }

    #[test]
    fn control_precedes_platform_for_new_and_saved_shortcuts() {
        let held = Modifiers {
            control: true,
            platform: true,
            ..Default::default()
        };
        assert_eq!(modifiers(&held), ["CTRL", "SUPER"]);
        assert_eq!(
            super::format_hotkey("SUPER + CTRL"),
            super::format_hotkey("CTRL + SUPER")
        );
        assert_eq!(
            super::format_hotkey("CTRL + SPACE"),
            if cfg!(windows) {
                "Ctrl + Space"
            } else {
                "CTRL + SPACE"
            }
        );
    }
    #[test]
    fn shortcut_capture_requires_a_modifier_and_normalizes_key_names() {
        let held = Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(modifiers(&held), ["CTRL", "SHIFT"]);
        assert_eq!(shortcut_keys("d", &held).unwrap(), ["CTRL", "SHIFT", "D"]);
        assert_eq!(shortcut_keys(" ", &held), shortcut_keys("space", &held));
        assert!(shortcut_keys("shift", &held).is_none());
        assert!(shortcut_keys("d", &Modifiers::default()).is_none());
    }
}
