//! Selectable styled text with optional clickable links.
//!
//! Combines `gpui_kit::StyledText` (arbitrary `TextRun`s: mixed body/mono fonts, inline code
//! pills, syntax highlighting, emphasis, strikethrough) with `gpui_kit::base::TextSelectionLayer`
//! so every word in the work timeline can be selected with the pointer and copied, while clicks
//! (without dragging) on validated external links open them via `App::open_url`.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun};
use gpui_kit::{
    App, BorderStyle, Bounds, Corners, CursorStyle, Edges, Element, ElementId, GlobalElementId,
    Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, MouseUpEvent, PaintQuad, Pixels, Point, SharedString, StyledText,
    Subscription, TextLayout, TextRun, Window, px, transparent_black,
};

/// A validated external link covering a UTF-8 byte range inside the rendered text.
#[derive(Clone, Debug)]
pub(super) struct LinkRange {
    pub range: Range<usize>,
    pub url: SharedString,
}

/// Rich styled text that participates in the window-wide [`gpui_kit::base::TextSelectionLayer`]
/// and opens clicked [`LinkRange`]s when the pointer did not drag.
pub(super) struct SelectableRichText {
    id: ElementId,
    text: SharedString,
    styled_text: StyledText,
    links: Rc<[LinkRange]>,
    document_order: u64,
    selection_color: Option<Hsla>,
}

impl SelectableRichText {
    pub fn new(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        runs: Vec<TextRun>,
    ) -> Self {
        let text: SharedString = text.into();
        let styled_text = StyledText::new(text.clone()).with_runs(runs);
        Self {
            id: id.into(),
            text,
            styled_text,
            links: Rc::from([]),
            document_order: 0,
            selection_color: None,
        }
    }

    pub fn links(mut self, links: Vec<LinkRange>) -> Self {
        self.links = Rc::from(links);
        self
    }

    pub fn document_order(mut self, order: u64) -> Self {
        self.document_order = order;
        self
    }

    #[allow(dead_code)]
    pub fn selection_color(mut self, color: Hsla) -> Self {
        self.selection_color = Some(color);
        self
    }

    fn link_at(links: &[LinkRange], layout: &TextLayout, position: Point<Pixels>) -> Option<SharedString> {
        let idx = layout.index_for_position(position).ok()?;
        links
            .iter()
            .find(|link| link.range.contains(&idx))
            .map(|link| link.url.clone())
    }

    fn paint_selection(
        layout: &TextLayout,
        range: Range<usize>,
        color: Hsla,
        window: &mut Window,
    ) {
        let (Some(start), Some(end)) = (
            layout.position_for_index(range.start),
            layout.position_for_index(range.end),
        ) else {
            return;
        };
        for bounds in selection_quad_bounds(start, end, layout.bounds(), layout.line_height()) {
            window.paint_quad(PaintQuad {
                bounds,
                background: color.into(),
                corner_radii: Corners::default(),
                border_widths: Edges::default(),
                border_color: transparent_black(),
                border_style: BorderStyle::default(),
            });
        }
    }
}

struct OwnedState {
    handle: TextSelectionHandle,
    _refresh: Subscription,
    pressed_link: Rc<RefCell<Option<(Point<Pixels>, SharedString)>>>,
}

pub(super) struct LayoutState {
    handle: TextSelectionHandle,
    pressed_link: Rc<RefCell<Option<(Point<Pixels>, SharedString)>>>,
}

fn selection_quad_bounds(
    start: Point<Pixels>,
    end: Point<Pixels>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
) -> Vec<Bounds<Pixels>> {
    if start.y == end.y {
        return vec![Bounds::from_corners(
            start,
            Point::new(end.x, end.y + line_height),
        )];
    }

    let mut quads = vec![Bounds::from_corners(
        start,
        Point::new(bounds.right(), start.y + line_height),
    )];
    if end.y > start.y + line_height {
        quads.push(Bounds::from_corners(
            Point::new(bounds.left(), start.y + line_height),
            Point::new(bounds.right(), end.y),
        ));
    }
    quads.push(Bounds::from_corners(
        Point::new(bounds.left(), end.y),
        Point::new(end.x, end.y + line_height),
    ));
    quads
}

impl IntoElement for SelectableRichText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SelectableRichText {
    type RequestLayoutState = LayoutState;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = window.with_element_state(
            global_id.expect("SelectableRichText must have a stable element id"),
            |retained: Option<OwnedState>, window| {
                let retained = retained.unwrap_or_else(|| {
                    let handle = TextSelectionHandle::new(self.text.clone(), cx);
                    let refresh = handle.refresh_window_on_change(window, cx);
                    OwnedState {
                        handle,
                        _refresh: refresh,
                        pressed_link: Rc::new(RefCell::new(None)),
                    }
                });
                (
                    LayoutState {
                        handle: retained.handle.clone(),
                        pressed_link: retained.pressed_link.clone(),
                    },
                    retained,
                )
            },
        );
        let (layout_id, ()) = self
            .styled_text
            .request_layout(global_id, inspector_id, window, cx);
        (layout_id, state)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled_text
            .prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let registration = TextSelectionRegistration::new(hitbox.clone(), bounds)
            .with_document_order(self.document_order)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(&state.handle, window, cx);
        state.handle.register(registration, window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.styled_text.layout().clone();
        let projection = state.handle.update_runs(
            &[
                TextSelectionRun::new(self.text.clone(), layout.clone(), bounds)
                    .with_document_order(self.document_order),
            ],
            cx,
        );
        let color = self
            .selection_color
            .unwrap_or_else(|| gpui_kit::base::Theme::global(cx).tokens.colors.selection);
        for range in projection.ranges().iter().flatten().cloned() {
            Self::paint_selection(&layout, range, color, window);
        }
        self.styled_text.paint(
            global_id,
            inspector_id,
            bounds,
            &mut (),
            &mut (),
            window,
            cx,
        );

        let over_link = !self.links.is_empty()
            && hitbox.is_hovered(window)
            && Self::link_at(&self.links, &layout, window.mouse_position()).is_some();
        window.set_cursor_style(
            if over_link {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            },
            hitbox,
        );

        if !self.links.is_empty() {
            let links_down = Rc::clone(&self.links);
            let layout_down = layout.clone();
            let hitbox_down = hitbox.clone();
            let pressed_down = state.pressed_link.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
                if phase != gpui_kit::DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || !hitbox_down.is_hovered(window)
                {
                    return;
                }
                let hit = Self::link_at(&links_down, &layout_down, event.position)
                    .map(|url| (event.position, url));
                *pressed_down.borrow_mut() = hit;
            });

            let links_up = Rc::clone(&self.links);
            let layout_up = layout;
            let pressed_up = state.pressed_link.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase != gpui_kit::DispatchPhase::Bubble || event.button != MouseButton::Left {
                    return;
                }
                let Some((down_pos, url)) = pressed_up.borrow_mut().take() else {
                    return;
                };
                let dx = (event.position.x - down_pos.x).abs();
                let dy = (event.position.y - down_pos.y).abs();
                if dx > px(4.) || dy > px(4.) {
                    return;
                }
                if Self::link_at(&links_up, &layout_up, event.position).as_ref() == Some(&url) {
                    cx.open_url(&url);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::{TextSelection, TextSelectionLayer};
    use gpui_kit::{
        Context, Modifiers, ParentElement as _, Render, Styled as _, TestAppContext, div, font,
        point,
    };

    struct RichLinkView;

    impl Render for RichLinkView {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let text = "open docs now";
            let run = TextRun {
                len: text.len(),
                font: font(crate::ui::theme::UiTheme::read(cx).fonts.body.clone()),
                color: crate::ui::theme::UiTheme::read(cx).colors.foreground.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let links = vec![LinkRange {
                range: 0..text.len(),
                url: "https://example.com/docs".into(),
            }];
            div()
                .size_full()
                .child(
                    div().w(px(260.)).h(px(32.)).child(
                        SelectableRichText::new("rich-link", text, vec![run]).links(links),
                    ),
                )
                .child(TextSelectionLayer)
        }
    }

    #[gpui_kit::test]
    fn dragging_selects_text_without_opening_link_and_clicking_opens_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::ui::theme::init(cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| RichLinkView);
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        // Dragging selects the text and must NOT open the link.
        cx.simulate_mouse_down(point(px(2.), px(10.)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            point(px(200.), px(10.)),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        cx.simulate_mouse_up(point(px(200.), px(10.)), MouseButton::Left, Modifiers::default());
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            assert!(
                !TextSelection::selected_text(window, cx).is_empty(),
                "dragging selects rich text"
            );
        });
        assert_eq!(cx.opened_url(), None, "dragging across a link does not open it");

        // Clicking without dragging opens the link.
        cx.simulate_click(point(px(24.), px(10.)), Modifiers::default());
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://example.com/docs"),
            "clicking a link opens its URL"
        );
    }
}
