use super::*;

impl Workspace {
    pub(in crate::workspace::root) fn render_panes(
        &self,
        project: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.layouts.get(&project) {
            None => match self.active_session(project) {
                Some(t) => self.render_pane(project, 0, t.id, false, true, cx),
                None => div().into_any_element(),
            },
            Some(l) if l.zoomed => {
                self.render_pane(project, l.focus, l.focused_session(), false, true, cx)
            }
            Some(l) => self.render_node(project, &l.root, l.focus, cx),
        }
    }

    pub(in crate::workspace::root) fn render_node(
        &self,
        project: usize,
        node: &Node,
        focus: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            Node::Leaf { pane, session } => {
                self.render_pane(project, *pane, *session, true, *pane == focus, cx)
            }
            Node::Split {
                id,
                axis,
                ratio,
                extent,
                a,
                b,
            } => {
                let (id, axis) = (*id, *axis);
                let row = axis == Axis::Row;
                // The divider's room is measured while painting; the first frame guesses.
                let measured = if extent.get() > 1. {
                    extent.get()
                } else {
                    1000.
                };
                let total = (measured - DIVIDER).max(1.);
                let min = if row { MIN_WIDTH } else { MIN_HEIGHT };
                let weak = cx.entity().downgrade();
                let resize_extent = extent.clone();
                let mut split = Resizable::new(
                    ("pane-split", id),
                    if row {
                        "Resize panes"
                    } else {
                        "Resize panes vertically"
                    },
                    px(ratio * total),
                )
                .first_limits(PaneLimits::new(px(min), px(100_000.)))
                .second_limits(PaneLimits::new(px(min), px(100_000.)))
                .on_resize(move |first, _, cx| {
                    let total = (resize_extent.get().max(DIVIDER + 1.) - DIVIDER).max(1.);
                    let first = *first;
                    weak.update(cx, |t, cx| t.set_split_ratio(project, id, first, total, cx))
                        .ok();
                })
                .first(self.render_node(project, a, focus, cx))
                .second(self.render_node(project, b, focus, cx));
                if !row {
                    split = split.vertical();
                }
                let probe = extent.clone();
                div()
                    .relative()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .child(split)
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                let now = f32::from(if row {
                                    bounds.size.width
                                } else {
                                    bounds.size.height
                                });
                                if (probe.get() - now).abs() > 0.5 {
                                    probe.set(now);
                                    window.refresh();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .into_any_element()
            }
        }
    }

    /// One pane. Unfocused panes in a split are veiled slightly rather than framed, so the
    /// terminal keeps every pixel and the keyboard's destination is still obvious.

    pub(in crate::workspace::root) fn render_pane(
        &self,
        project: usize,
        pane: usize,
        session: usize,
        multi: bool,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(t) = self.terminals.iter().find(|t| t.id == session) else {
            return div().into_any_element();
        };
        let view = t.view.clone();
        // A program that asked for mouse events keeps its right clicks.
        let owns_mouse = view.read(cx).reports_mouse();
        let theme = UiTheme::read(cx).clone();
        let veil = (multi && !focused).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(theme.colors.background.opacity(0.32))
        });
        let body = div()
            .id(("pane", pane))
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(view)
            .children(veil)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| this.pane_context(project, session, cx)),
            );
        if owns_mouse {
            body.into_any_element()
        } else {
            Menu::new(&t.pane_menu, "Pane actions")
                .size_full()
                .context_area(body)
                .into_any_element()
        }
    }

    // ---- tab menu --------------------------------------------------------
}
