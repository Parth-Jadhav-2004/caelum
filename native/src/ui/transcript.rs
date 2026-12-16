//! Selection uses gpui-base's window-level drag, hit-testing and copy
//! handling. Only the highlight differs from SelectableText. It ends at
//! the shaped trailing space of each wrapped line, including on resize.
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, HitboxBehavior, Hsla, InspectorElementId,
    LayoutId, Pixels, SharedString, StyledText, Subscription, TextLayout, Window, fill, point, px,
    size,
};
use gpui_base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun};
use std::{cell::Cell, ops::Range, rc::Rc};

pub(super) struct TranscriptText {
    id: ElementId,
    value: SharedString,
    text: StyledText,
    selection: Hsla,
}

impl TranscriptText {
    pub(super) fn new(id: SharedString, value: SharedString, selection: Hsla) -> Self {
        Self {
            id: id.into(),
            text: StyledText::new(value.clone()),
            value,
            selection,
        }
    }
}

pub(super) struct Selection {
    handle: TextSelectionHandle,
    _repaint: Subscription,
    last: Cell<Option<(usize, usize)>>,
    value: SharedString,
}

impl Element for TranscriptText {
    type RequestLayoutState = Rc<Selection>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let selection = window.with_element_state(
            id.expect("transcripts have a stable id"),
            |previous: Option<Rc<Selection>>, window| {
                // Never apply a stale range to a different result in the same panel.
                let state = previous
                    .filter(|s| s.value == self.value)
                    .unwrap_or_else(|| {
                        let handle = TextSelectionHandle::new(self.value.clone(), cx);
                        Rc::new(Selection {
                            _repaint: handle.refresh_window_on_change(window, cx),
                            handle,
                            last: Cell::new(None),
                            value: self.value.clone(),
                        })
                    });
                (state.clone(), state)
            },
        );
        let (layout, ()) = self.text.request_layout(id, inspector, window, cx);
        (layout, selection)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text
            .prepaint(id, inspector, bounds, &mut (), window, cx);
        let hit = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let registration = TextSelectionRegistration::new(hit, bounds)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(&state.handle, window, cx);
        state.handle.register(registration, window, cx);
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.text.layout();
        let run = TextSelectionRun::new(self.value.clone(), layout.clone(), bounds);
        let selection = state.handle.update_runs(&[run], cx);
        let selected = selection.ranges().first().and_then(Option::as_ref);
        let current = selected.map(|r| (r.start, r.end));
        if state.last.replace(current) != current {
            window.refresh();
        }
        if let Some(bytes) = selected {
            paint_range(layout, bytes, self.selection, window);
        }
        self.text
            .paint(id, inspector, bounds, &mut (), &mut (), window, cx);
    }
}

fn paint_range(layout: &TextLayout, bytes: &Range<usize>, color: Hsla, window: &mut Window) {
    let height = layout.line_height();
    let mut origin = layout.bounds().origin;
    let mut offset = 0;
    for line in layout.line_layouts() {
        if bytes.end <= offset {
            break;
        }
        let end = offset + line.len();
        if bytes.start < end {
            // Indexes are UTF-8 byte positions, not character counts. Use the
            // original line's glyph positions for both ends and every soft
            // wrap. This needs two index lookups per paragraph, no re-shaping.
            let raw = &line.unwrapped_layout;
            let start_x = raw.x_for_index(bytes.start.saturating_sub(offset));
            let end_x = raw.x_for_index(bytes.end.min(end) - offset);
            let wraps = line.wrap_boundaries().iter().map(|boundary| {
                raw.runs[boundary.run_ix].glyphs[boundary.glyph_ix]
                    .position
                    .x
            });
            let mut left = px(0.);
            for right in wraps.chain([raw.width]) {
                if let Some(band) = overlap(start_x..end_x, left..right) {
                    window.paint_quad(fill(
                        Bounds::new(
                            origin + point(band.start, px(0.)),
                            size(band.end - band.start, height),
                        ),
                        color,
                    ));
                }
                left = right;
                origin.y += height;
            }
        } else {
            origin.y += line.size(height).height;
        }
        offset = end + 1; // The hard line break occupies one byte.
    }
}

fn overlap(selection: Range<Pixels>, line: Range<Pixels>) -> Option<Range<Pixels>> {
    let start = selection.start.max(line.start);
    let end = selection.end.min(line.end);
    (start < end).then_some(start - line.start..end - line.start)
}

#[cfg(test)]
mod tests {
    use super::{overlap, px};

    #[test]
    fn drag_stops_at_actual_wrap_points_instead_of_the_parent_width() {
        let range = px(31.)..px(174.);
        assert_eq!(
            overlap(range.clone(), px(0.)..px(66.5)),
            Some(px(31.)..px(66.5))
        );
        assert_eq!(
            overlap(range.clone(), px(66.5)..px(152.)),
            Some(px(0.)..px(85.5))
        );
        assert_eq!(
            overlap(range.clone(), px(152.)..px(284.)),
            Some(px(0.)..px(22.))
        );
        assert_eq!(overlap(range.clone(), px(174.)..px(284.)), None);
        assert_eq!(overlap(range, px(0.)..px(31.)), None);
    }
}
