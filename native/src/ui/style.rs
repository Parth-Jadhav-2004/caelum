use super::*;
use gpui::{FontWeight, Hsla, Stateful};

gpui_kit_assets::icon_assets!(pub(super) Assets,[
    House,ChartNoAxesColumn,RotateCcwClock,BookOpen,Settings,PanelLeft,PanelLeftClose,PanelLeftOpen,Clock3,Square,RotateCcw,ChevronLeft,Ellipsis,Mic,CircleStop,Pause,Play,
    CircleCheck,Check,Eye,Copy,Trash,Search,Download,RefreshCw,Plus,X,ArrowRight,ArrowLeft,
    ArrowUpRight,ChevronRight,ChevronDown,AudioLines,CalendarDays,Cloud,Cpu,ShieldCheck,Sun,Moon,KeyRound,FlaskConical,EyeOff,OctagonX,Info,
]);

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub keyboard_cues: bool,
    pub dark: bool,
    pub bg: Hsla,
    pub rail: Hsla,
    pub panel: Hsla,
    pub hover: Hsla,
    pub border: Hsla,
    pub ink: Hsla,
    pub quiet: Hsla,
    pub accent: Hsla,
    pub wash: Hsla,
    pub reverse: Hsla,
    pub danger: Hsla,
    pub primary: Hsla,
    pub input: Hsla,
    pub popover: Hsla,
    pub ring: Hsla,
}
// A pointer move changes GPUI's hover modality. It does not move the
// keyboard focus. Keep its styling until a pointer press or touch while
// still letting GPUI check the current focus handle on every frame.
pub(super) trait KeyboardFocus: InteractiveElement {
    fn link_focus(self, p: Palette) -> Self {
        self.keyboard_focus(p.keyboard_cues, move |s| {
            s.bg(p.hover).text_color(p.ink).shadow(vec![
                BoxShadow::new(px(0.), px(0.), p.ring).spread_radius(px(2.)),
            ])
        })
    }
    fn keyboard_focus(
        self,
        visible: bool,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement,
    ) -> Self {
        if visible { self.focus(style) } else { self }
    }
}
impl<T: InteractiveElement> KeyboardFocus for T {}

// Composite solid controls using the same byte precision as the reference
// surface. Color and alpha are quantized separately in a premultiplied
// layer. Keep real transparency on overlays and variable backgrounds.
pub(super) fn solid(surface: Hsla, color: Hsla, opacity: f32) -> Hsla {
    let bg = surface.to_rgb();
    let fg = color.to_rgb();
    let inverse = 255. - (opacity * 255.).round_ties_even();
    let mix = |dst: f32, src: f32| {
        let over = ((src * 255.).round() * opacity).round_ties_even();
        let under = ((dst * 255.).round() * inverse / 255.).round_ties_even();
        (over + under).min(255.) / 255.
    };
    Rgba {
        r: mix(bg.r, fg.r),
        g: mix(bg.g, fg.g),
        b: mix(bg.b, fg.b),
        a: 1.,
    }
    .into()
}
impl Palette {
    pub(super) fn field_fill(self) -> Hsla {
        solid(self.bg, self.input, 0.3)
    }
    pub fn from(cfg: &Config, appearance: WindowAppearance) -> Self {
        let dark = match cfg.desktop.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let contrast = cfg.app.high_contrast;
        let pick = |d, l| Hsla::from(rgb(if dark { d } else { l }));
        let accent = match cfg.desktop.color_theme.as_str() {
            "caelum-iris" => pick(0xc4b5ed, 0x675394),
            "caelum-ochre" => pick(0xdec586, 0x795a18),
            _ => pick(0x6ee7b7, 0x237557),
        };
        Self {
            keyboard_cues: false,
            dark,
            accent,
            bg: if contrast {
                pick(0x020202, 0xffffff)
            } else {
                pick(0x121214, 0xfbfbfa)
            },
            rail: pick(0x0e0e10, 0xf4f4f3),
            panel: pick(0x18181b, 0xf4f4f3),
            hover: pick(0x1f1f23, 0xeaeae8),
            popover: pick(0x1c1c20, 0xffffff),
            border: if contrast {
                pick(0x808080, 0x666666)
            } else {
                pick(0x26262b, 0xe7e7e5)
            },
            ink: if contrast {
                pick(0xffffff, 0x111111)
            } else {
                pick(0xededef, 0x222226)
            },
            quiet: if contrast {
                pick(0xcecece, 0x333333)
            } else {
                pick(0x96969f, 0x606068)
            },
            wash: pick(0x1f1f23, 0xeaeae8),
            reverse: pick(0x121214, 0xfbfbfa),
            danger: pick(0xf2555a, 0xb52d38),
            primary: pick(0xe8e8ea, 0x27272b),
            input: pick(0x64646e, 0x86868e),
            ring: pick(0x96969f, 0x73737c),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Tone {
    Primary,
    Neutral,
    NeutralOn(Hsla),
    Secondary,
    Quiet,
    QuietOn(Hsla),
    Selected,
    DisabledQuiet,
    DisabledPrimary,
    DisabledOutline(Hsla),
    DisabledSecondary(Hsla),
}
pub(super) fn hstack() -> Div {
    div().flex().flex_row().items_center()
}
pub(super) fn vstack() -> Div {
    div().flex().flex_col().min_w_0()
}
pub(super) fn space() -> Div {
    div().flex_1().min_w(px(4.))
}
pub(super) fn glyph(icon: Icon, size: f32, color: Hsla) -> Canvas<()> {
    icons::symbol(icons::Symbol::Lucide(icon), size, color)
}
// GPUI rounds a text element's intrinsic width up to a whole logical pixel.
// Use the original shaped advance where many adjacent runs share a line.
pub(super) fn run_width(window: &Window, value: &str, size: f32, font: Font) -> Pixels {
    window
        .text_system()
        .shape_line(
            value.to_owned().into(),
            px(size),
            &[TextRun {
                len: value.len(),
                font,
                ..Default::default()
            }],
            None,
        )
        .width()
}
pub(super) fn text(value: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div()
        .min_w_0()
        .text_size(px(size))
        .line_height(px(if size == 12. {
            16.
        } else if size == 20. {
            28.
        } else if size == 28. {
            32.
        } else {
            size + 6.
        }))
        .text_color(color)
        .child(value.into())
}
pub(super) fn alert(id: &'static str, message: &'static str, p: Palette) -> Stateful<Div> {
    text(message, 14., p.ink)
        .line_height(px(21.))
        .w_full()
        .id(id)
        .role(Role::Alert)
        .aria_label(message)
}
pub(super) fn strong(value: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    text(value, size, color).font_weight(FontWeight::SEMIBOLD)
}

// Shape the word as one run so the -0.055em tracking is applied to Inter's
// actual advances, without rounding the width of each letter to a flex box.
#[derive(IntoElement)]
struct Wordmark(Hsla);
impl RenderOnce for Wordmark {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        const NAME: &str = "caelum";
        let size = px(22.);
        let spacing = size * -0.055;
        let mut font = window.text_style().font();
        font.weight = FontWeight::MEDIUM;
        let line = window.text_system().shape_line(
            NAME.into(),
            size,
            &[TextRun {
                font,
                len: NAME.len(),
                color: self.0,
                ..Default::default()
            }],
            None,
        );
        let width = line.width() + spacing * NAME.len() as f32;
        div()
            .id("wordmark")
            .role(Role::Label)
            .aria_label(NAME)
            .w(width)
            .h(size * 1.5)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let baseline =
                            bounds.center().y + (line.ascent - line.descent - px(1.)) / 2.;
                        for run in &line.runs {
                            for glyph in &run.glyphs {
                                let x =
                                    bounds.left() + glyph.position.x + spacing * glyph.index as f32;
                                let _ = window.paint_glyph(
                                    point(x, baseline),
                                    run.font_id,
                                    glyph.id,
                                    size,
                                    self.0,
                                );
                            }
                        }
                    },
                )
                .size_full(),
            )
    }
}

pub(super) fn brand(p: Palette, sidebar: bool) -> Div {
    // The setup line is 33px tall. Its 32px inline SVG starts at the
    // rounded 0.5px offset, while the sidebar centers the mark on the row.
    let mark = icons::symbol(icons::Symbol::Mark, 32., p.ink)
        .when(!sidebar, |mark| mark.self_start().mt(px(1.)));
    hstack().gap(px(8.)).child(mark).child(Wordmark(p.ink))
}
pub(super) fn keycaps(shortcut: &str, p: Palette, large: bool) -> Stateful<Div> {
    let mut keys = hstack()
        .when(large, |d| d.focus_target())
        .id(SharedString::from(format!("keys-{shortcut}")))
        .flex_wrap()
        .gap(px(if large { 5. } else { 4. }))
        .aria_label(shortcut.to_owned());
    for (index, part) in shortcut.split('+').map(str::trim).enumerate() {
        let label = if cfg!(windows) {
            match part {
                "SUPER" => "Win",
                "CTRL" => "Ctrl",
                "SHIFT" => "Shift",
                "ALT" => "Alt",
                "SPACE" => "Space",
                name => name,
            }
        } else {
            part
        };
        if index != 0 {
            keys = keys.child(
                text("+", if large { 20. } else { 12. }, p.quiet)
                    .font_weight(FontWeight::MEDIUM)
                    .when(large, |d| d.relative().top(px(-2.))),
            );
        }
        keys = keys.child(
            hstack()
                .justify_center()
                .min_w(px(if large { 40. } else { 30. }))
                .h(px(if large { 40. } else { 28. }))
                .font_family(if cfg!(windows) {
                    "Consolas"
                } else {
                    "monospace"
                })
                .px(px(if large { 8. } else { 7. }))
                .bg(if large { p.bg } else { p.panel })
                .border_1()
                .border_b(px(if large { 3. } else { 2. }))
                .border_color(p.input)
                .rounded(px(if large { 8. } else { 4. }))
                .child(
                    text(label.to_owned(), if large { 20. } else { 12. }, p.ink)
                        .font_weight(FontWeight::MEDIUM),
                ),
        );
    }
    keys
}
pub(super) fn panel(p: Palette) -> Div {
    vstack()
        .flex_shrink_0()
        .w_full()
        .bg(p.panel)
        .rounded(px(10.))
        .p(px(24.))
        .gap(px(16.))
}
pub(super) fn title(value: impl Into<SharedString>, p: Palette) -> Stateful<Div> {
    let value = value.into();
    text(value.clone(), 14., p.ink)
        .font_weight(FontWeight::MEDIUM)
        .id(SharedString::from(format!("heading-{value}")))
        .role(Role::Heading)
        .aria_label(value)
}
pub(super) fn note(value: impl Into<SharedString>, p: Palette) -> Div {
    text(value, 12., p.quiet)
}
pub(super) fn number(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',')
        }
        out.push(c);
    }
    out
}
// CSS first paints a button as one layer, then blends the whole layer
// with its parent. GPUI opacity would blend the text over the already
// dimmed fill a second time, reducing contrast on disabled buttons.
pub(super) fn disabled_color(surface: Hsla, color: Hsla) -> Hsla {
    composite_half(surface, color, f32::floor)
}

fn reversed_label(surface: Hsla, ink: Hsla) -> Hsla {
    // Round the reversed glyph layer to the closest 8-bit coverage before
    // converting to HSL. Leaving half a channel loses light contrast.
    composite_half(surface, ink, f32::round)
}

fn composite_half(surface: Hsla, color: Hsla, quantize: fn(f32) -> f32) -> Hsla {
    let a = surface.to_rgb();
    let b = color.to_rgb();
    let half = |x: f32, y: f32| quantize(((x * 255.).round() + (y * 255.).round()) * 0.5) / 255.;
    Rgba {
        r: half(a.r, b.r),
        g: half(a.g, b.g),
        b: half(a.b, b.b),
        a: 1.,
    }
    .into()
}
pub(super) fn button(
    p: Palette,
    cx: &Context<Workspace>,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    tone: Tone,
    cmd: Cmd,
) -> Stateful<Div> {
    let label = label.into();
    let (ink, bg, border) = match tone {
        Tone::Primary => (p.reverse, p.primary, transparent_black()),
        Tone::Neutral | Tone::NeutralOn(_) => (
            p.ink,
            match tone {
                _ if !p.dark => p.bg,
                Tone::NeutralOn(surface) => solid(surface, p.input, 0.3),
                _ => p.input.opacity(0.3),
            },
            if p.dark { p.input } else { p.border },
        ),
        Tone::Secondary => (p.ink, p.hover, transparent_black()),
        Tone::Quiet | Tone::QuietOn(_) | Tone::DisabledQuiet => {
            (p.ink, transparent_black(), transparent_black())
        }
        Tone::Selected => (p.ink, p.wash, transparent_black()),
        Tone::DisabledPrimary => (
            reversed_label(p.bg, p.reverse),
            disabled_color(p.bg, p.primary),
            transparent_black(),
        ),
        Tone::DisabledOutline(surface) => (
            disabled_color(surface, p.ink),
            disabled_color(
                surface,
                if p.dark {
                    solid(surface, p.input, 0.3)
                } else {
                    p.bg
                },
            ),
            disabled_color(surface, if p.dark { p.input } else { p.border }),
        ),
        Tone::DisabledSecondary(surface) => (
            disabled_color(surface, p.ink),
            disabled_color(surface, p.hover),
            transparent_black(),
        ),
    };
    // A focus outline must not change the flex item's intrinsic size. On a
    // transparent control with a variable background, keep the band inside
    // its edge so the shadow cannot tint the entire area behind the label.
    let focus_bg = match tone {
        Tone::QuietOn(surface) => surface,
        _ => bg,
    };
    let ring = gpui::BoxShadow::new(px(0.), px(0.), p.ring.opacity(0.5)).spread_radius(px(3.));
    let ring = if focus_bg.a < 1. { ring.inset() } else { ring };
    let id: SharedString = id.into();
    let enabled = !matches!(
        tone,
        Tone::DisabledPrimary
            | Tone::DisabledQuiet
            | Tone::DisabledOutline(_)
            | Tone::DisabledSecondary(_)
    );
    let hover = match tone {
        Tone::Primary => p.primary.opacity(0.9),
        Tone::Secondary => p.hover.opacity(0.8),
        Tone::NeutralOn(surface) if p.dark => solid(surface, p.input, 0.5),
        Tone::Neutral if p.dark => p.input.opacity(0.5),
        Tone::QuietOn(surface) if p.dark => solid(surface, p.hover, 127. / 255.),
        Tone::Quiet if p.dark => p.hover.opacity(0.5),
        _ => p.hover,
    };
    hstack()
        .when(enabled, |d| d.focus_target())
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .when(enabled, |b| b.tab_index(0))
        .justify_center()
        .gap(px(8.))
        .h(px(36.))
        .px(px(16.))
        .flex_shrink_0()
        .rounded(px(8.))
        .when(
            matches!(
                tone,
                Tone::Neutral | Tone::NeutralOn(_) | Tone::DisabledOutline(_)
            ),
            |d| d.border_1().border_color(border),
        )
        .text_color(ink)
        .bg(bg)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(14.))
        .line_height(px(20.))
        .whitespace_nowrap()
        .when(enabled, |d| {
            d.cursor_pointer()
                .when(!matches!(cmd, Cmd::Help | Cmd::Tab(_)), |d| {
                    d.hover(move |s| s.bg(hover))
                })
                .keyboard_focus(p.keyboard_cues, move |s| {
                    let s = if matches!(tone, Tone::QuietOn(_)) {
                        s.bg(focus_bg)
                    } else {
                        s
                    };
                    s.shadow(vec![ring])
                })
                .on_click(
                    cx.listener(move |view, _, window, cx| view.dispatch(cmd.clone(), window, cx)),
                )
        })
        .when(!enabled, |d| {
            d.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                .when(matches!(tone, Tone::DisabledQuiet), |b| b.opacity(0.5))
        })
        .child(label)
}
// Keep fractional label widths when a group of buttons shares a line.
#[derive(IntoElement)]
pub(super) struct InlineButton {
    button: Stateful<Div>,
    label: &'static str,
    extra_width: Pixels,
    outlined: bool,
}
impl InlineButton {
    pub(super) fn outlined(button: Stateful<Div>, label: &'static str) -> Self {
        Self {
            outlined: true,
            ..Self::plain(button, label)
        }
    }
    pub(super) fn plain(button: Stateful<Div>, label: &'static str) -> Self {
        Self {
            label,
            button,
            extra_width: px(32.),
            outlined: false,
        }
    }
    pub(super) fn icon(
        p: Palette,
        cx: &Context<Workspace>,
        id: &'static str,
        label: &'static str,
        tone: Tone,
        icon: Icon,
        cmd: Cmd,
    ) -> Self {
        let outlined = matches!(tone, Tone::Neutral | Tone::DisabledOutline(_));
        let tone = if matches!(tone, Tone::Neutral) {
            Tone::NeutralOn(p.bg)
        } else {
            tone
        };
        let icon_color = match tone {
            Tone::DisabledOutline(surface) => disabled_color(surface, p.ink),
            _ => p.ink,
        };
        let button = button(p, cx, id, label, tone, cmd)
            .px(px(12.))
            .flex_row_reverse()
            .child(glyph(icon, 16., icon_color));
        Self {
            label,
            button,
            extra_width: px(2. * 12. + 16. + 8.),
            outlined,
        }
    }
}
impl RenderOnce for InlineButton {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let width = home::inline_width(window, self.label, 14., FontWeight::MEDIUM);
        // CSS borders consume whole device pixels, even at fractional DPI.
        let scale = window.scale_factor();
        let edges = if self.outlined {
            px(2. * scale.floor().max(1.) / scale)
        } else {
            px(0.)
        };
        self.button.w(width + self.extra_width + edges)
    }
}

pub(super) fn icon_button(
    p: Palette,
    cx: &Context<Workspace>,
    id: impl Into<SharedString>,
    label: &str,
    icon: Icon,
    cmd: Cmd,
) -> Stateful<Div> {
    let label = label.to_owned();
    let id: SharedString = id.into();
    hstack()
        .focus_target()
        .id(id)
        .size(px(36.))
        .justify_center()
        .flex_shrink_0()
        .rounded(px(8.))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .text_color(p.quiet)
        .when(!matches!(cmd, Cmd::Tab(Tab::Updates)), |d| {
            d.hover(move |s| s.bg(p.hover).text_color(p.ink))
        })
        .keyboard_focus(p.keyboard_cues, move |s| s.border_1().border_color(p.ring))
        // A tooltip on the menu trigger can cover the export warning while
        // the pointer stays over the button. Keep its accessible label.
        .when(
            !matches!(
                cmd,
                Cmd::Sidebar | Cmd::Model("menu", _) | Cmd::Expand("history-menu")
            ),
            |d| {
                d.tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx)
                })
            },
        )
        .on_click(cx.listener(move |v, _, w, cx| v.dispatch(cmd.clone(), w, cx)))
        .child(glyph(icon, 16., p.ink).size_full())
}
pub(super) fn toggle(
    p: Palette,
    cx: &Context<Workspace>,
    label: &'static str,
    active: bool,
    cmd: Cmd,
) -> Stateful<Div> {
    hstack()
        .focus_target()
        .id(label)
        .role(Role::Switch)
        .aria_toggled(if active {
            Toggled::True
        } else {
            Toggled::False
        })
        .aria_label(format!("{label} {}", if active { "on" } else { "off" }))
        .tab_index(0)
        .w(px(40.))
        .h(px(24.))
        .rounded_full()
        .p(px(4.))
        .flex_shrink_0()
        .cursor_pointer()
        .when(active, |d| d.justify_end())
        .bg(if active {
            p.primary
        } else {
            p.input.opacity(if p.dark { 0.8 } else { 1. })
        })
        .keyboard_focus(p.keyboard_cues, move |s| s.border_1().border_color(p.ink))
        .on_click(cx.listener(move |v, _, w, cx| v.dispatch(cmd.clone(), w, cx)))
        .child(
            div()
                .size(px(16.))
                .rounded_full()
                .bg(if p.dark && !active { p.ink } else { p.bg }),
        )
}

#[cfg(test)]
mod tests {
    use super::{disabled_color, reversed_label, rgb, solid};

    #[test]
    fn disabled_label_and_fill_blend_separately_with_the_page() {
        let white = reversed_label(rgb(0xffffff).into(), rgb(0xfbfbfa).into()).to_rgb();
        assert_eq!(
            [white.r, white.g, white.b].map(|v| (v * 255.).round() as u8),
            [253; 3]
        );
        for (surface, color, expected) in [
            (0x121214, 0xe8e8ea, 0x7d7d7f),
            (0x121214, 0x121214, 0x121214),
            (0xffffff, 0x27272b, 0x939395),
            (0xfbfbfa, 0x27272b, 0x919192),
            (0x121214, 0x2b2b2f, 0x1e1e21),
            (0x121214, 0xededef, 0x7f7f81),
        ] {
            let fill = disabled_color(rgb(surface).into(), rgb(color).into()).to_rgb();
            let round = |v: f32| (v * 255.).round() as u32;
            assert_eq!(
                round(fill.r) << 16 | round(fill.g) << 8 | round(fill.b),
                expected
            );
        }
    }

    #[test]
    fn known_surfaces_round_like_premultiplied_color_layers() {
        for (surface, color, opacity, expected) in [
            (0x121214, 0x64646e, 0.3, 0x2b2b2f),
            (0x121214, 0x1f1f23, 127. / 255., 0x18181b),
            (0x020202, 0x64646e, 0.3, 0x1f1f22),
            (0x18181b, 0xe8e8ea, 0.25, 0x4c4c4e),
            (0x121214, 0xe8e8ea, 0.2, 0x3c3c3f),
            (0x121214, 0xe8e8ea, 0.7, 0xa7a7aa),
            (0x020202, 0xe8e8ea, 0.7, 0xa3a3a5),
            (0xfbfbfa, 0x27272b, 0.7, 0x676769),
            (0xffffff, 0x27272b, 0.7, 0x68686b),
        ] {
            let fill = solid(rgb(surface).into(), rgb(color).into(), opacity).to_rgb();
            let round = |v: f32| (v * 255.).round() as u32;
            assert_eq!(
                round(fill.r) << 16 | round(fill.g) << 8 | round(fill.b),
                expected
            );
        }
    }
}
