// X11 root coordinates in physical pixels, as [x, y, width, height].
type Rect = [i32; 4];

fn intersection([x, y, w, h]: Rect, [a, b, c, d]: Rect) -> Option<Rect> {
    let left = x.max(a);
    let top = y.max(b);
    let width = (x + w).min(a.saturating_add(c)).saturating_sub(left);
    let height = (y + h).min(b.saturating_add(d)).saturating_sub(top);
    (width > 0 && height > 0).then_some([left, top, width, height])
}

pub(super) fn desktop_bounds(
    setup: Rect,
    monitors: impl Iterator<Item = Rect>,
    work: Rect,
    [left, right, top, bottom]: [u32; 4],
    scale: f32,
) -> Rect {
    let monitor = monitors.max_by_key(|m| {
        intersection(setup, *m).map_or(0, |[_, _, w, h]| i64::from(w) * i64::from(h))
    });
    let [x, y, w, h] = monitor.map_or(work, |m| intersection(m, work).unwrap_or(m));
    let axis = |origin, span: i32, frame: u32, preferred: f32| {
        let available = span - frame.min((span - 1) as u32) as i32;
        let client = ((preferred * scale).round() as i32).clamp(1, available);
        // NorthWestGravity uses the outer frame origin and client dimensions.
        (origin + (available - client) / 2, client)
    };
    let (x, width) = axis(x, w, left.saturating_add(right), 960.);
    let (y, height) = axis(y, h, top.saturating_add(bottom), 720.);
    [x, y, width, height]
}

#[test]
fn desktop_ignores_setup_offset_within_monitor() {
    let area = [0, 0, 1366, 768];
    for setup in [[353, 134, 660, 500], [706, 268, 660, 500]] {
        assert_eq!(
            desktop_bounds(setup, [area].into_iter(), area, [0; 4], 1.),
            [203, 24, 960, 720]
        );
    }
}

#[test]
fn desktop_fits_frame_on_monitor_with_most_overlap() {
    let monitors = [[0, 0, 1920, 1080], [1920, 0, 1600, 1080]];
    assert_eq!(
        desktop_bounds(
            [1800, 100, 660, 500],
            monitors.into_iter(),
            [0, 40, 3520, 1040],
            [6, 6, 32, 8],
            1.5
        ),
        [1994, 40, 1440, 1000]
    );
}
