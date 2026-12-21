use super::*;

const MOBILE_WIDTH: f32 = 768.;
const FULL_RAIL: f32 = 184.;
const ICON_RAIL: f32 = 48.;

fn pane_width(width: f32, show_labels: bool) -> f32 {
    // Once the main navigation docks it consumes part of the viewport.
    // Evaluate the secondary navigation against the space it actually gets.
    let rail = if width < MOBILE_WIDTH {
        0.
    } else if show_labels {
        FULL_RAIL
    } else {
        ICON_RAIL
    };
    width - rail
}
fn compact_settings(width: f32, show_labels: bool) -> bool {
    pane_width(width, show_labels) < 640.
}
// Leave room for page padding, gaps and each card's download action.
fn model_grid(width: f32) -> usize {
    if width >= 1024. {
        3
    } else if width >= 704. {
        2
    } else {
        1
    }
}
impl Workspace {
    pub(super) fn model_layout(&self) -> usize {
        model_grid(pane_width(self.shell.width, true))
    }
}

impl Page {
    fn underlying(self, previous: Option<Page>) -> Page {
        match (self, previous) {
            (Page::Settings, None | Some(Page::Settings)) => Page::Home,
            (Page::Settings, Some(page)) => page,
            _ => self,
        }
    }
}

const PAGES: [Page; 6] = [
    Page::Home,
    Page::History,
    Page::Dictionary,
    Page::Insights,
    Page::Models,
    Page::Settings,
];

#[derive(Default)]
pub(super) struct Shell {
    pub scroll: ScrollHandle,
    backdrop_generation: u64,
    settings_backdrop: Option<(Size<Pixels>, bool, Arc<RenderImage>)>,
    pub settings_scroll: ScrollHandle,
    pub sheet_scroll: ScrollHandle,
    pub drag: Option<(Axis, Pixels, f32)>,
    pub content_right: std::rc::Rc<std::cell::Cell<Pixels>>,
    pub detail_return: Option<FocusHandle>,
    pub width: f32,
    pub drawer: bool,
    pub palette: bool,
    pub index: usize,
    pub correction: Option<String>,
    pub return_focus: Option<FocusHandle>,
    pub manage_keys: bool,
    pub calendar_focus: Option<NaiveDate>,
    pub calendar_handle: Option<FocusHandle>,
    pub menu: Option<controls::Menu>,
    pub shortcut: Option<Vec<String>>,
    pub alternate: bool,
    pub previous: Option<Page>,
    pub mic: bool,
    pub mic_passed: bool,
    pub save_id: u64,
}

fn backdrop(id: &'static str) -> Stateful<Div> {
    vstack()
        .id(id)
        .occlude()
        .absolute()
        .inset_0()
        .bg(black().opacity(0.5))
        .items_center()
        .justify_center()
        .p(px(16.))
}
pub(super) fn heading(label: &'static str, p: Palette) -> Stateful<Div> {
    strong(label, 20., p.ink)
        .id("main-title")
        .role(Role::Heading)
        .aria_label(label)
        .flex_shrink_0()
}
pub(super) fn dialog(p: Palette, label: impl Into<SharedString>) -> Stateful<Div> {
    vstack()
        .id("dialog")
        .occlude()
        .role(Role::Dialog)
        .aria_label(label)
        .w_full()
        .max_w(px(512.))
        .p(px(24.))
        .gap(px(16.))
        .rounded(px(10.))
        .bg(p.bg)
        .border_1()
        .border_color(p.border)
        .shadow_lg()
}
impl Workspace {
    pub(super) fn save_focus(&mut self, w: &Window, cx: &App) {
        self.shell.return_focus = w.focused(cx);
    }
    pub(super) fn return_focus(&mut self, w: &mut Window, cx: &mut App) {
        let focus = self
            .shell
            .return_focus
            .take()
            .unwrap_or_else(|| self.focus.clone());
        w.focus(&focus, cx);
        if w.last_input_was_keyboard() {
            scroll::reveal_focus(w, cx);
        }
    }
    fn menu_options(&self, cx: &App) -> Vec<(&'static str, Icon, Cmd)> {
        let q = self.value("command", cx).trim().to_lowercase();
        let mut items: Vec<_> = PAGES
            .into_iter()
            .map(|page| (page.label(), page.icon(), Cmd::Page(page)))
            .collect();
        if self.progress.complete && !self.shell.manage_keys {
            items.push(("Manage keys", Icon::Settings, Cmd::ManageKeys));
        }
        items.retain(|(name, _, _)| name.to_lowercase().contains(&q));
        items
    }
    fn command_palette(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let items = self.menu_options(cx);
        let mut content = vstack().px(px(8.)).pt(px(4.)).pb(px(4.));
        if items.is_empty() {
            content = content.child(
                text("No matching page.", 14., p.ink)
                    .py(px(24.))
                    .text_center(),
            );
        } else {
            content = content.child(note("Navigation", p).px(px(8.)).py(px(6.)));
        }
        for (i, (label, icon, cmd)) in items.into_iter().enumerate() {
            content = content.child(
                hstack()
                    .id(("command", i))
                    .h(px(44.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .gap(px(8.))
                    .cursor_pointer()
                    .tab_index(0)
                    .role(Role::MenuItem)
                    .aria_label(label)
                    .when(i == self.shell.index, |d| d.bg(p.hover))
                    .hover(move |s| s.bg(p.hover))
                    .on_click(cx.listener(move |view, _, w, cx| view.dispatch(cmd.clone(), w, cx)))
                    .child(glyph(icon, 16., p.quiet).h_full())
                    .child(text(label, 14., p.ink)),
            );
        }
        dialog(p, "Go to…")
            .p_0()
            .gap_0()
            .bg(p.popover)
            .on_mouse_down_out(cx.listener(|v, _, w, cx| v.dispatch(Cmd::Cancel, w, cx)))
            .child(
                hstack()
                    .h(px(48.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(self.input("command", "Go to…")),
            )
            .child(
                icon_button(p, cx, "close-command", "Close", Icon::X, Cmd::Cancel)
                    .size(px(16.))
                    .absolute()
                    .top(px(16.))
                    .right(px(16.))
                    .track_focus(&self.overlay[0]),
            )
            .child(content)
    }
    /// Focus stays within the current overlay. Input editors also bind Tab,
    /// so handle it in the capture phase before passing on ordinary typing.
    fn overlay_tab(&self, reverse: bool, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let handles = if let Some(ask) = &self.confirm {
            ask.focus.to_vec()
        } else if self.shell.mic {
            self.overlay[..2].to_vec()
        } else if self.shell.palette {
            vec![
                self.fields["command"].read(cx).focus_handle(cx),
                self.overlay[0].clone(),
            ]
        } else if self.shell.correction.is_some() {
            let mut fields = vec![
                self.areas["correction"].read(cx).focus_handle(cx),
                self.areas["spelling"].read(cx).focus_handle(cx),
            ];
            if self.correction_preview(cx).is_some_and(|(_, n)| n > 0) {
                fields.push(self.overlay[1].clone());
            }
            fields.push(self.overlay[0].clone());
            fields
        } else if self.wizard.sheet {
            let mut items = vec![self.overlay[0].clone()];
            for id in ["stt-url", "stt-model", "cleanup-model"] {
                items.push(self.fields[id].read(cx).focus_handle(cx));
            }
            items.push(self.overlay[2].clone());
            items
        } else if self.shell.drawer {
            self.overlay[1..].to_vec()
        } else {
            return false;
        };
        let current = handles.iter().position(|h| h.is_focused(w));
        let next = if reverse {
            (current.unwrap_or(0) + handles.len() - 1) % handles.len()
        } else {
            current.map_or(0, |i| (i + 1) % handles.len())
        };
        w.focus(&handles[next], cx);
        true
    }
    // GPUI input and Root both bind Tab as an action. These events have to
    // run before action dispatch, including when a multiline editor has focus.
    fn skip_navigation(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.reset_scroll();
        w.focus(&self.heading_focus, cx);
        cx.notify();
    }
    pub(super) fn intercept(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        if self.invalid.is_some() && key.key != "tab" {
            return;
        }
        if self.theme_key(&key.key, w, cx) || self.model_menu_key(&key.key, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        match key.key.as_str() {
            "enter" if self.skip_focus.is_focused(w) => self.skip_navigation(w, cx),
            "tab" => {
                self.end_edit();
                if self.shell.menu.is_some() {
                    self.shell.menu = None;
                    cx.notify();
                }
                if !self.overlay_tab(key.modifiers.shift, w, cx) {
                    if key.modifiers.shift {
                        w.focus_prev(cx);
                    } else {
                        w.focus_next(cx);
                    }
                }
                if self.page == Page::Settings
                    && self.confirm.is_none()
                    && !self.shell.mic
                    && !self.shell.palette
                    && !self.settings_focus.contains_focused(w, cx)
                {
                    // Skip the background controls as focus wraps around the dialog.
                    let start = w.focused(cx);
                    loop {
                        if key.modifiers.shift {
                            w.focus_prev(cx);
                        } else {
                            w.focus_next(cx);
                        }
                        if self.settings_focus.contains_focused(w, cx) || w.focused(cx) == start {
                            break;
                        }
                    }
                }
                scroll::reveal_focus(w, cx);
            }
            "up" | "down" if self.shell.palette => {
                let n = self.menu_options(cx).len().max(1);
                self.shell.index = (self.shell.index + if key.key == "up" { n - 1 } else { 1 }) % n;
                cx.notify();
            }
            "enter" if self.shell.palette && !self.overlay[0].is_focused(w) => {
                if let Some((_, _, cmd)) = self.menu_options(cx).get(self.shell.index) {
                    self.dispatch(cmd.clone(), w, cx);
                }
            }
            "left" | "right" | "up" | "down"
                if self.move_model_focus(matches!(key.key.as_str(), "right" | "down"), w, cx) => {}
            "escape" if self.library.preview.is_some() => {
                self.library.preview = None;
                cx.notify();
            }
            "escape" if self.shell.menu.is_some() => {
                self.shell.menu = None;
                cx.notify();
            }
            "escape" if self.library.menu.is_some() => {
                self.library.menu = None;
                cx.notify();
            }
            "escape" if self.shell.shortcut.is_none() && !key.modifiers.modified() => {
                self.dispatch(Cmd::Cancel, w, cx)
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }
    fn shortcut(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if w.default_prevented() || self.invalid.is_some() {
            return;
        }
        if self.controls_key(e, w, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        let key = &e.keystroke.key;
        let modifier = e.keystroke.modifiers.control || e.keystroke.modifiers.platform;
        let modal = self.page == Page::Settings
            || self.wizard.sheet
            || self.shell.correction.is_some()
            || self.confirm.is_some()
            || self.shell.drawer
            || self.shell.mic;
        if modifier && !modal && key == "k" && !e.is_held {
            self.dispatch(Cmd::Palette, w, cx);
        } else if self.shell.palette {
            return;
        } else if modifier
            && !modal
            && self.shell.width < MOBILE_WIDTH
            && key == "b"
            && self.progress.complete
            && !self.shell.manage_keys
        {
            if !e.is_held {
                self.dispatch(Cmd::Sidebar, w, cx);
            }
        } else if modifier
            && !modal
            && key == "f"
            && self.page == Page::History
            && self.progress.complete
        {
            self.fields["query"].update(cx, |s, cx| s.focus(w, cx));
            scroll::reveal_focus(w, cx);
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
        cx.notify();
    }
    fn sidebar_toggle(&self, open: bool, cx: &Context<Self>) -> Stateful<Div> {
        icon_button(
            self.p,
            cx,
            "sidebar",
            "Toggle Sidebar",
            if open {
                Icon::PanelLeftClose
            } else {
                Icon::PanelLeftOpen
            },
            Cmd::Sidebar,
        )
        .aria_expanded(open)
        .aria_keyshortcuts("Control+B Meta+B")
        .size(px(32.))
    }
    fn sidebar(&self, compact: bool, mobile: bool, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let mut rail = vstack()
            .id("main-navigation")
            .role(Role::Navigation)
            .aria_label("Main navigation")
            .flex_shrink_0()
            .w(px(if mobile {
                288.
            } else if compact {
                ICON_RAIL
            } else {
                FULL_RAIL
            }))
            .h_full()
            .bg(p.rail)
            .border_r_1()
            .border_color(p.border);
        if mobile {
            rail = rail.child(
                hstack()
                    .justify_end()
                    .child(self.sidebar_toggle(true, cx).track_focus(&self.overlay[1])),
            );
        }
        let mut nav = vstack()
            .flex_1()
            .min_h_0()
            .pt(px(20.))
            .px(px(8.))
            .gap(px(4.));
        for (index, page) in PAGES.into_iter().enumerate() {
            if page == Page::Settings {
                nav = nav.child(space());
            }
            let color = match page {
                Page::Home => 0xf97316,
                Page::History => 0x3985ef,
                Page::Dictionary => 0x9061db,
                Page::Insights => 0x099c83,
                Page::Models => 0x2884cb,
                Page::Settings => 0x747986,
            };
            let selected = page == self.screen_page();
            let item = hstack()
                .id(SharedString::from(format!("nav-{page:?}")))
                .role(Role::Button)
                .aria_label(page.label())
                .tab_index(0)
                .when(mobile, |d| d.track_focus(&self.overlay[index + 2]))
                .h(px(40.))
                .flex_shrink_0()
                .rounded(px(8.))
                .p(px(8.))
                .gap(px(8.))
                .cursor_pointer()
                .when(selected, |d| d.bg(p.hover).font_weight(FontWeight::MEDIUM))
                .keyboard_focus(p.keyboard_cues, move |s| s.border_2().border_color(p.ring))
                .on_click(cx.listener(move |v, _, w, cx| v.dispatch(Cmd::Page(page), w, cx)))
                .child(
                    hstack()
                        .flex_shrink_0()
                        .justify_center()
                        .rounded(px(6.))
                        .size(px(23.))
                        .bg(rgb(color))
                        .child(glyph(page.icon(), 15., white())),
                )
                .when(!compact, |d| d.child(page.label()))
                .when(compact, |d| {
                    d.tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(page.label()).build(w, cx)
                    })
                });
            nav = nav.child(item);
        }
        rail.child(nav).when(!compact, |d| {
            let (label, action) = if self.pending && self.update.is_some() {
                ("Review downloaded update", release::Action::Prompt)
            } else {
                ("Download app update", release::Action::Download)
            };
            d.child(
                hstack()
                    .justify_between()
                    .p(px(10.))
                    .flex_shrink_0()
                    .child(
                        button(p, cx, "help", "Help", Tone::QuietOn(p.rail), Cmd::Help)
                            .when(mobile, |d| d.track_focus(&self.overlay[8]))
                            .px(px(6.))
                            .h(px(32.)),
                    )
                    .child(space())
                    .child(
                        icon_button(
                            p,
                            cx,
                            "app-updates",
                            label,
                            Icon::Download,
                            Cmd::Update(action),
                        )
                        .size(px(30.))
                        .mr(px(4.))
                        .when(mobile, |d| d.track_focus(&self.overlay[9]))
                        .when(self.update.is_some(), |d| {
                            d.bg(p.wash).text_color(p.primary).shadow(vec![
                                BoxShadow::new(px(0.), px(0.), p.primary.opacity(0.45))
                                    .blur_radius(px(10.))
                                    .spread_radius(px(1.)),
                            ])
                        }),
                    )
                    .child(
                        text(crate::updates::embedded_version(), 12., p.quiet)
                            .whitespace_nowrap()
                            .flex_shrink_0(),
                    ),
            )
        })
    }
    // A confirmation can sit above the provider sheet. Both subtrees stay
    // mounted, so each dialog owns its own focus handles and return target.
    pub(super) fn ask(
        &mut self,
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
        cmd: Cmd,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let history_menu = matches!(cmd, Cmd::Delete(None)) && self.page == Page::History;
        if history_menu && !self.activity.can_delete_all() {
            return;
        }
        let return_to = match &cmd {
            _ if history_menu => self.history_delete_focus.clone(),
            Cmd::RemoveKey(_) if self.wizard.sheet => self.overlay[2].clone(),
            Cmd::Model("remove", id) => self.library.radios[id].trigger.focus.clone(),
            _ => w.focused(cx).unwrap_or_else(|| self.focus.clone()),
        };
        let focus = std::array::from_fn(|_| cx.focus_handle().tab_stop(true));
        if !history_menu {
            self.expanded = None;
        }
        self.notice = None;
        w.focus(&focus[0], cx);
        self.confirm = Some(Pending {
            focus,
            return_to,
            title: title.into(),
            body: body.into(),
            cmd,
        });
    }
    pub(super) fn close_confirmation(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Cmd> {
        let pending = self.confirm.take()?;
        if matches!(pending.cmd, Cmd::Delete(None))
            && self.page == Page::History
            && (self.expanded != Some("history-menu") || !self.activity.can_delete_all())
        {
            w.focus(&self.history_menu_focus, cx);
        } else {
            w.focus(&pending.return_to, cx);
        }
        Some(pending.cmd)
    }
    fn confirmation(&self, ask: &Pending, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let action = match ask.cmd {
            Cmd::Update(release::Action::Install(_)) => "Update & restart",
            Cmd::Control(CaptureAction::StopService) => "Discard and stop",
            Cmd::Delete(_) | Cmd::DropRule(_) => "Delete",
            Cmd::Model("remove", _) => "Remove",
            Cmd::RemoveKey(_) => "Remove key",
            _ => ask.title.trim_end_matches('?'),
        };
        let small = self.shell.width < 640.;
        let cancel = button(
            p,
            cx,
            "cancel-dialog",
            "Cancel",
            Tone::NeutralOn(p.bg),
            Cmd::Cancel,
        )
        .track_focus(&ask.focus[0]);
        let accept = button(
            p,
            cx,
            "confirm-dialog",
            action.to_owned(),
            Tone::Primary,
            Cmd::Confirm,
        )
        .track_focus(&ask.focus[1]);
        let controls = if small {
            vstack().child(accept).child(cancel)
        } else {
            hstack().justify_end().child(cancel).child(accept)
        };
        dialog(p, ask.title.clone())
            .child(
                vstack()
                    .gap(px(8.))
                    .when(small, |d| d.text_center())
                    .child(strong(ask.title.clone(), 20., p.ink))
                    .child(text(ask.body.clone(), 14., p.quiet)),
            )
            .child(controls.gap(px(8.)))
    }
    pub(super) fn correction_preview(&self, cx: &App) -> Option<(String, usize)> {
        let source = self.shell.correction.as_ref()?;
        let from = self.value("correction", cx).trim().to_owned();
        let to = self.value("spelling", cx);
        if from.is_empty() || from.chars().count() > 200 || to.trim().is_empty() {
            return None;
        }
        let mut rules = self.cfg.cleanup.replacements.clone();
        rules.insert(from.clone(), to);
        Some(quality::replace(source, &rules, Some(&from)))
    }
    fn correction_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let preview = self.correction_preview(cx);
        let enabled = preview.as_ref().is_some_and(|(_, n)| *n > 0);
        let mut body=dialog(p,"Remember this correction").on_mouse_down_out(cx.listener(|v,_,w,cx|v.dispatch(Cmd::Cancel,w,cx)))
            .child(strong("Remember this correction",20.,p.ink).line_height(px(20.)))
            .child(icon_button(p,cx,"close-correction","Close",Icon::X,Cmd::Cancel).size(px(16.)).absolute().right(px(16.)).top(px(16.)).track_focus(&self.overlay[0]))
            .child(text(if self.cfg.cleanup.online_replacements{"Apply this spelling to future online and local dictations."}
                else{"Apply this spelling to future local dictations. You can enable online replacements in Vocabulary."},14.,p.quiet))
            .child(self.area("correction","Heard phrase",60.))
            .when(self.value("correction",cx).chars().count()>200,|d|d.child(text("Shorten the heard phrase to 200 characters or fewer.",14.,p.ink)))
            .child(self.area("spelling","Intended spelling",60.));
        if let Some((out, n)) = preview {
            body = body.child(
                vstack()
                    .child(note(
                        format!("Preview · {n} {}", if n == 1 { "match" } else { "matches" }),
                        p,
                    ))
                    .child(
                        vstack()
                            .id("correction-example")
                            .max_h(px(192.))
                            .overflow_y_scroll()
                            .child(text(out, 14., p.ink).line_height(px(21.))),
                    ),
            );
        }
        body.child(
            button(
                p,
                cx,
                "save-correction",
                "Save correction",
                if enabled {
                    Tone::Primary
                } else {
                    Tone::DisabledPrimary
                },
                Cmd::SaveCorrection,
            )
            .when(enabled, |d| d.track_focus(&self.overlay[1])),
        )
    }
    pub(super) fn compact_settings(&self) -> bool {
        compact_settings(self.shell.width, true)
    }

    pub(super) fn screen_page(&self) -> Page {
        self.page.underlying(self.shell.previous)
    }

    pub(super) fn update_settings_backdrop(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page == page {
            return;
        }
        self.shell.backdrop_generation += 1;
        self.shell.settings_backdrop = None;
        // Only render Caelum's own previous scene. Never capture the desktop,
        // setup or the credential editor. Unsupported renderers keep the dimmer.
        if page != Page::Settings || !self.progress.complete || self.shell.manage_keys {
            return;
        }
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        let dark = self.p.dark;
        let generation = self.shell.backdrop_generation;
        let Ok(frame) = window.render_to_image() else {
            return;
        };
        background(
            window,
            cx,
            move || {
                let mut blurred = image::imageops::fast_blur(&frame, 2. * scale);
                // GPUI's texture atlas expects BGRA.
                for pixel in blurred.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                Ok(Arc::new(RenderImage::new([image::Frame::new(blurred)])))
            },
            move |view, result, _, _| {
                if view.shell.backdrop_generation == generation
                    && let Ok(image) = result
                {
                    view.shell.settings_backdrop = Some((viewport, dark, image));
                }
            },
        );
    }

    fn settings_dialog(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.p;
        let viewport = window.viewport_size();
        let margin = if viewport.width < px(640.) || viewport.height < px(480.) {
            px(16.)
        } else if viewport.width < px(900.) || viewport.height < px(640.) {
            px(36.)
        } else {
            px(64.)
        };
        let content = self
            .settings(cx)
            .px(px(14.))
            .py(px(10.))
            .rounded(px(14.))
            .bg(p.bg)
            .border_1()
            .border_color(p.border);
        let body = if self.compact_settings() {
            vstack().gap(px(12.)).child(self.tabs(cx)).child(content)
        } else {
            hstack()
                .items_start()
                .gap(px(16.))
                .child(self.tabs(cx))
                .child(content.flex_1().min_w_0())
        };
        let page = self
            .settings_alerts(vstack().w_full().p(px(16.)).gap(px(12.)), cx)
            .child(body);
        let dialog = vstack()
            .id("settings-dialog")
            .role(Role::Dialog)
            .aria_label("Settings")
            .track_focus(&self.settings_focus)
            .w(viewport.width - margin * 2.)
            .h(viewport.height - margin * 2.)
            .occlude()
            .rounded(px(18.))
            .shadow_lg()
            .bg(p.rail)
            .overflow_hidden()
            .child(
                hstack()
                    .px(px(20.))
                    .pt(px(14.))
                    .child(heading("Settings", p).track_focus(&self.heading_focus))
                    .child(space())
                    .child(icon_button(
                        p,
                        cx,
                        "close-settings",
                        "Close settings",
                        Icon::X,
                        Cmd::Cancel,
                    )),
            )
            .child(
                vstack()
                    .flex_1()
                    .min_h_0()
                    .id("settings-scroll")
                    .overflow_y_scroll()
                    .focus_viewport(&self.shell.settings_scroll)
                    .child(page.flex_shrink_0()),
            );
        vstack()
            .absolute()
            .inset_0()
            .when_some(
                self.shell.settings_backdrop.as_ref(),
                |d, (size, dark, image)| {
                    d.when(*size == viewport && *dark == p.dark, |d| {
                        d.child(img(image.clone()).absolute().inset_0().size_full())
                    })
                },
            )
            .child(backdrop("settings-backdrop").child(dialog))
    }

    fn main_area(
        &self,
        screen_page: Page,
        mobile: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let mut main = vstack().h_full().flex_1().min_w_0();
        let small = self.shell.width < 640.;
        if mobile {
            main = main.child(
                hstack()
                    .h(px(48.))
                    .flex_shrink_0()
                    .px(px(if small { 16. } else { 32. }))
                    .child(self.sidebar_toggle(false, cx)),
            );
        }
        let mut page = vstack()
            .w_full()
            .flex_shrink_0()
            .max_w(px(if screen_page == Page::Models {
                1440.
            } else {
                1024.
            }))
            .px(px(if small { 16. } else { 32. }))
            .py(px(22.))
            .gap(px(
                if matches!(screen_page, Page::Insights | Page::Models) {
                    14.
                } else {
                    24.
                },
            ));
        if screen_page != Page::Home {
            page = page.child(
                heading(screen_page.label(), p).when(self.page != Page::Settings, |d| {
                    d.track_focus(&self.heading_focus)
                }),
            );
        }
        if screen_page == Page::Models {
            page = self.settings_alerts(page, cx);
        }
        let screen = match screen_page {
            Page::Home => self.home(window, cx),
            Page::History => self.history(window, cx),
            Page::Insights => self.insights(cx),
            Page::Models => self.models_page(window, cx),
            Page::Settings => unreachable!(),
            Page::Dictionary => self.dictionary(cx),
        };
        page = page.child(screen.flex_shrink_0());
        main.child(self.viewport(page, cx))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.last_input_was_touch() {
            self.p.keyboard_cues = false;
        } else if window.last_input_was_keyboard() {
            self.p.keyboard_cues = true;
        }
        let p = self.p;
        self.shell.width = window.viewport_size().width.into();
        let mobile = self.shell.width < MOBILE_WIDTH;
        if !mobile {
            self.shell.drawer = false;
        }
        let setup = !self.progress.complete || self.shell.manage_keys;
        let modal = self.shell.drawer
            || self.confirm.is_some()
            || self.shell.palette
            || self.shell.correction.is_some()
            || self.shell.mic;
        let mut root = hstack()
            .id("caelum")
            .size_full()
            .relative()
            .bg(p.bg)
            .text_color(p.ink)
            .text_size(px(14.))
            .line_height(px(20.))
            .font_family("Inter")
            .font_features(FontFeatures(Arc::new(vec![
                ("cv11".into(), 1),
                ("ss01".into(), 1),
            ])))
            .track_focus(&self.focus)
            .tab_group()
            .capture_key_down(cx.listener(Self::shortcut))
            .capture_any_mouse_down(cx.listener(|v, _, _, cx| {
                if std::mem::take(&mut v.p.keyboard_cues) {
                    cx.notify();
                }
            }))
            .on_modifiers_changed(cx.listener(Self::modifier_change))
            .on_mouse_move(cx.listener(Self::drag_scroll))
            .capture_any_mouse_up(cx.listener(|v, _, _, _| v.shell.drag = None));
        if let Some(recovery) = &self.invalid {
            return root.child(recovery.view(self, window, cx));
        }
        if setup {
            root = root.child(self.setup(window, cx));
        } else {
            // Keep the link first in tab order and paint its focused label above the rail.
            root = root.child(
                div()
                    .id("skip")
                    .absolute()
                    .top(px(8.))
                    .left(px(8.))
                    .size(px(1.))
                    .role(Role::Link)
                    .aria_label("Skip to content")
                    .tab_index(0)
                    .track_focus(&self.skip_focus)
                    .on_click(cx.listener(|v, _, w, cx| v.skip_navigation(w, cx))),
            );
            if !mobile {
                root = root.child(self.sidebar(false, false, cx));
            }
            let screen = self.screen_page();
            root = root.child(self.main_area(screen, mobile, window, cx));
            if self.page == Page::Settings {
                root = root.child(self.settings_dialog(window, cx));
            }
            if self.page != Page::Settings && self.skip_focus.is_focused(window) && !modal {
                root = root.child(
                    div()
                        .id("skip-label")
                        .absolute()
                        .top(px(8.))
                        .left(px(8.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.ring)
                        .occlude()
                        .cursor_pointer()
                        .on_click(cx.listener(|v, _, w, cx| v.skip_navigation(w, cx)))
                        .child("Skip to content"),
                );
            }
            if !modal
                && (self.page != Page::Home || self.busy.is_some())
                && let Some(banner) = self.banner(cx)
            {
                root = root.child(
                    vstack()
                        .absolute()
                        .bottom(px(24.))
                        .right(px(24.))
                        .w(px(356.))
                        .rounded(px(8.))
                        .shadow_lg()
                        .bg(p.popover)
                        .border_1()
                        .border_color(p.border)
                        .child(banner),
                );
            } else if !modal && let Some(notification) = self.notification(window, cx) {
                root = root.child(notification);
            }
        }
        if self.wizard.sheet {
            root = root.child(
                backdrop("sheet-backdrop")
                    .items_end()
                    .p_0()
                    .child(self.setup_sheet(cx)),
            );
        }
        if let Some(ask) = &self.confirm {
            let layer = backdrop("dialog-backdrop").child(self.confirmation(ask, cx));
            root = if self.expanded == Some("history-menu") {
                root.child(deferred(layer).with_priority(3))
            } else {
                root.child(layer)
            };
        } else if self.shell.mic {
            root = root.child(backdrop("dialog-backdrop").child(self.mic_dialog(cx)));
        } else if self.shell.palette {
            root = root.child(backdrop("dialog-backdrop").child(self.command_palette(cx)));
        } else if self.shell.correction.is_some() {
            root = root.child(backdrop("dialog-backdrop").child(self.correction_dialog(cx)));
        } else if self.shell.drawer {
            root =
                root.child(backdrop("dialog-backdrop").p_0().items_start().child(
                    self.sidebar(false, true, cx).occlude().on_mouse_down_out(
                        cx.listener(|v, _, w, cx| v.dispatch(Cmd::Cancel, w, cx)),
                    ),
                ));
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{compact_settings, model_grid, pane_width};

    #[test]
    fn settings_overlay_keeps_the_same_content_page() {
        use super::{PAGES, Page};
        for page in PAGES.into_iter().filter(|p| *p != Page::Settings) {
            assert_eq!(Page::Settings.underlying(Some(page)), page);
            assert_eq!(page.underlying(Some(Page::Home)), page);
        }
        assert_eq!(Page::Settings.underlying(None), Page::Home);
    }

    #[test]
    fn model_cards_fit_the_default_and_minimum_window() {
        for labels in [true, false] {
            assert_eq!(model_grid(pane_width(960., labels)), 2);
            assert_eq!(model_grid(pane_width(480., labels)), 1);
        }
        assert_eq!(model_grid(1280.), 3);
    }

    #[test]
    fn settings_follow_the_available_pane_including_the_docked_sidebar() {
        assert!(compact_settings(480., true));
        assert!(!compact_settings(710., true));
        assert!(compact_settings(768., true));
        assert!(!compact_settings(768., false));
        assert!(!compact_settings(1024., true));
    }
}
