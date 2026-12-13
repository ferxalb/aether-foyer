use super::*;

impl Workspace {
    /// Actual process state, from the PTY. Never provider data.
    pub(in crate::workspace::root) fn process_state(
        &self,
        t: &TermSession,
        cx: &gpui_kit::App,
    ) -> (String, bool) {
        match t.view.read(cx).exited() {
            Some(e) => (format!("Exited ({})", e.code), false),
            None => ("Running".into(), true),
        }
    }

    // ---- badges --------------------------------------------------------

    /// Compact trailing content of a project row: attention bell and live session count.

    pub(in crate::workspace::root) fn project_badge(
        &self,
        id: usize,
        cx: &gpui_kit::App,
    ) -> Option<gpui_kit::AnyElement> {
        let live = self.live_sessions(id, cx);
        let attention = self.project_attention(id);
        if live == 0 && attention == 0 {
            return None;
        }
        let theme = UiTheme::read(cx);
        let c = &theme.colors;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .when(attention > 0, |el| {
                    el.child(
                        div()
                            .id(("project-attention", id))
                            .aria_label(format!("{attention} need attention"))
                            .child(
                                hugeicon(HugeIcon::BellRing)
                                    .size(px(13.))
                                    .text_color(c.warning),
                            ),
                    )
                })
                .when(live > 0, |el| {
                    el.child(
                        div()
                            .id(("project-live", id))
                            .aria_label(format!("{live} running sessions"))
                            .text_size(theme.text(12.))
                            .text_color(c.muted_foreground)
                            .child(live.to_string()),
                    )
                })
                .into_any_element(),
        )
    }

    // ---- rendering -----------------------------------------------------
}
