use super::*;
fn metric(label: &str, value: String, p: Palette) -> Div {
    vstack()
        .flex_1()
        .py(px(4.))
        .gap(px(5.))
        .child(note(label.to_string(), p))
        .child(text(value, 22., p.ink).font_weight(FontWeight::MEDIUM))
}
fn day_colors(p: Palette, words: i64, selected: bool) -> (Hsla, Hsla) {
    if selected {
        return (p.primary, p.reverse);
    }
    match words {
        1000.. => (p.primary.opacity(0.7), p.reverse),
        500.. => (p.primary.opacity(0.35), p.ink),
        100.. => (p.primary.opacity(0.2), p.ink),
        1.. => (p.primary.opacity(0.1), p.ink),
        _ => (p.hover.opacity(0.4), p.ink),
    }
}
impl Workspace {
    pub(super) fn insights(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let Some(s) = &self.activity.summary else {
            return vstack()
                .gap(px(12.))
                .items_start()
                .child(alert("insights-failure", "Couldn’t load your activity.", p))
                .child(InlineButton::outlined(
                    button(
                        p,
                        cx,
                        "retry-activity",
                        "Try again",
                        Tone::NeutralOn(p.bg),
                        Cmd::RetryActivity,
                    ),
                    "Try again",
                ));
        };
        let totals = [
            ("Words today", number(s.today_words)),
            ("Words this month", number(s.month_words)),
            ("Total words", number(s.total_words)),
            ("Words/min", format!("{:.0}", s.wpm)),
        ];
        let mut grid = vstack().gap(px(9.));
        for cells in totals.chunks(if self.shell.width < 840. { 2 } else { 4 }) {
            grid = grid.child(
                hstack().items_start().gap(px(9.)).children(
                    cells
                        .iter()
                        .map(|(label, value)| metric(label, value.clone(), p)),
                ),
            );
        }
        let mut bars = hstack().items_end().gap(px(5.)).h(px(130.)).w_full();
        let max = s.daily.values().copied().max().unwrap_or(1).max(1);
        for (&day, &words) in &s.daily {
            let height = (82. * words as f32 / max as f32).max(3.84);
            let bar = vstack()
                .h_full()
                .flex_1()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(note(words.to_string(), p))
                .child(
                    div()
                        .id(SharedString::from(format!("bar-{day}")))
                        .role(Role::Image)
                        .aria_label(format!("{day}: {words} words"))
                        .w_full()
                        .max_w(px(48.))
                        .rounded_t(px(8.))
                        .bg(solid(p.bg, p.primary, 0.7))
                        .h(px(height)),
                )
                .child(note(day.format("%a").to_string(), p));
            bars = bars.child(bar);
        }
        let chart = vstack()
            .gap(px(12.))
            .child(title("The last seven days", p))
            .child(bars)
            .when(s.daily.values().all(|&n| n == 0), |d| {
                d.child(text("Your first dictation starts the chart.", 14., p.quiet))
            });
        vstack()
            .gap(px(12.))
            .child(grid)
            .child(chart)
            .child(self.calendar(s, cx))
    }
    fn calendar(&self, summary: &Summary, cx: &Context<Self>) -> Div {
        let p = self.p;
        let today = Local::now().date_naive();
        let focus = self
            .shell
            .calendar_focus
            .filter(|d| d.with_day(1) == Some(self.month))
            .unwrap_or_else(|| {
                if today.with_day(1) == Some(self.month) {
                    today
                } else {
                    self.month
                }
            });
        let mut calendar = vstack().gap(px(9.)).child(
            hstack()
                .gap(px(8.))
                .child(title("Daily usage", p))
                .child(space())
                .child(icon_button(
                    p,
                    cx,
                    "prev-month",
                    "Previous month",
                    Icon::ChevronLeft,
                    Cmd::Month(-1),
                ))
                .child(text(self.month.format("%B %Y").to_string(), 14., p.ink))
                .child(if today.with_day(1) == Some(self.month) {
                    hstack().child(
                        hstack()
                            .id("next-month")
                            .role(Role::Button)
                            .aria_label("Next month")
                            .a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                            .size(px(36.))
                            .justify_center()
                            .child(glyph(Icon::ChevronRight, 16., p.ink.opacity(0.5))),
                    )
                } else {
                    hstack().child(icon_button(
                        p,
                        cx,
                        "next-month",
                        "Next month",
                        Icon::ChevronRight,
                        Cmd::Month(1),
                    ))
                }),
        );
        let mut grid=vstack().gap(px(8.)).id("calendar").role(Role::Group).aria_label("Daily usage calendar")
            .aria_description("Use arrow keys to move by day or week, Home and End to move within a week, Enter to select and Escape to clear.");
        let mut labels = hstack().gap(px(8.));
        for weekday in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] {
            labels = labels.child(note(weekday, p).flex_1().text_center());
        }
        grid = grid.child(labels);
        let start = self.month - Days::new(self.month.weekday().num_days_from_sunday() as u64);
        for week in 0..6 {
            let first = start + Days::new(week * 7);
            if first > self.month && first.month() != self.month.month() {
                break;
            }
            let mut cells = hstack().gap(px(8.));
            for day in 0..7 {
                let date = first + Days::new(day);
                if date.month() != self.month.month() {
                    cells = cells.child(div().flex_1());
                    continue;
                }
                let n = summary.activity.get(&date).copied().unwrap_or(0);
                let selected = self.day == Some(date);
                let (color, ink) = day_colors(p, n, selected);
                let cell = hstack()
                    .when(date == focus, |d| d.focus_target())
                    .id(SharedString::from(date.to_string()))
                    .flex_1()
                    .h(px(29.))
                    .justify_center()
                    .rounded(px(8.))
                    .bg(color)
                    .role(Role::Button)
                    .aria_label(format!("{date}: {n} words"))
                    .aria_toggled(if selected {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .when(date > today, |d| {
                        d.a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                    })
                    .when(date > today && n == 0, |d| d.bg(solid(p.bg, p.hover, 0.2)))
                    .when(date > today && n > 0, |d| d.opacity(0.5))
                    .when(date <= today, |d| {
                        d.cursor_pointer()
                            .when(!selected, |d| {
                                d.hover(move |s| s.border_2().border_color(p.accent))
                            })
                            .keyboard_focus(p.keyboard_cues, move |s| {
                                s.border_2().border_color(p.ring).shadow(vec![
                                    BoxShadow::new(px(0.), px(0.), p.ring.opacity(0.5))
                                        .spread_radius(px(3.)),
                                ])
                            })
                            .when(date == focus, |d| {
                                d.tab_index(0)
                                    .when_some(self.shell.calendar_handle.as_ref(), |d, handle| {
                                        d.track_focus(handle)
                                    })
                            })
                            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                                let week = date.weekday().num_days_from_sunday() as i64;
                                let delta = match e.keystroke.key.as_str() {
                                    "left" => -1,
                                    "right" => 1,
                                    "up" => -7,
                                    "down" => 7,
                                    "home" => -week,
                                    "end" => 6 - week,
                                    _ => return,
                                };
                                let Some(next) =
                                    date.checked_add_signed(chrono::TimeDelta::days(delta))
                                else {
                                    return;
                                };
                                let next = next.min(today);
                                v.month = next.with_day(1).unwrap();
                                v.shell.calendar_focus = Some(next);
                                if let Some(handle) = v.shell.calendar_handle.clone() {
                                    w.on_next_frame(move |w, cx| {
                                        w.focus(&handle, cx);
                                        scroll::reveal_focus(w, cx);
                                    });
                                }
                                w.prevent_default();
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .on_click(
                                cx.listener(move |v, _, w, cx| v.dispatch(Cmd::Day(date), w, cx)),
                            )
                    })
                    .child(
                        text(
                            date.day().to_string(),
                            12.,
                            if date > today && n == 0 {
                                p.ink.opacity(0.5)
                            } else {
                                ink
                            },
                        )
                        .font_weight(FontWeight::MEDIUM),
                    );
                cells = cells.child(cell);
            }
            grid = grid.child(cells);
        }
        let summary_text = if let Some(day) = self.day {
            let count = summary.activity.get(&day).copied().unwrap_or_default();
            format!(
                "{} · {} {}",
                day.format("%B %-d, %Y"),
                number(count),
                if count == 1 { "word" } else { "words" }
            )
        } else {
            "Select a day to see its word count.".to_owned()
        };
        calendar = calendar.child(
            text(
                summary_text.clone(),
                14.,
                if self.day.is_some() { p.ink } else { p.quiet },
            )
            .font_weight(FontWeight::MEDIUM)
            .id("daily-count")
            .role(Role::Status)
            .aria_label(summary_text),
        );
        calendar = calendar.child(grid);
        calendar.child(
            hstack()
                .gap(px(8.))
                .child(note("Less", p))
                .child(
                    hstack().gap(px(4.)).children(
                        [0.1, 0.2, 0.35, 0.7]
                            .map(|a| div().rounded(px(5.)).size(px(12.)).bg(p.primary.opacity(a))),
                    ),
                )
                .child(note("More", p)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, Hsla, Palette, WindowAppearance, day_colors, solid};
    fn luminance(color: Hsla) -> f32 {
        let c = color.to_rgb();
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }
    #[test]
    fn day_numbers_contrast_with_every_activity_level_and_selection() {
        for theme in ["light", "dark"] {
            let mut cfg = Config::default();
            cfg.desktop.theme = theme.into();
            let p = Palette::from(&cfg, WindowAppearance::Light);
            for n in [0, 1, 100, 500, 1000] {
                for selected in [false, true] {
                    let (fill, ink) = day_colors(p, n, selected);
                    let a = luminance(solid(p.bg, fill, fill.a));
                    let b = luminance(ink);
                    assert!(
                        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                        "{theme} {n} {selected}"
                    );
                }
            }
        }
    }
}
