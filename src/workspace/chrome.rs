use super::*;

impl Workspace {
    pub(super) fn icon_button(
        &self,
        id: &'static str,
        icon: HugeIcon,
        label: &'static str,
        on_click: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let theme = UiTheme::read(cx).clone();
        let color = theme.colors.muted_foreground;
        let button = style_button(
            gpui_kit::base::Button::new(id),
            false,
            ButtonVariant::Ghost,
            ButtonSize::IconSm,
            &theme,
        )
        .accessibility_label(label)
        .child(hugeicon(icon).size(px(16.)).text_color(color))
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)));
        tooltip((id, 1usize), label, button, window, cx)
    }

    pub(super) fn header(
        &self,
        id: &'static str,
        left_inset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let inset = if left_inset {
            crate::window_chrome::controls_inset(window).max(px(12.))
        } else {
            px(12.)
        };
        let bar = div()
            .id(id)
            .flex_shrink_0()
            .w_full()
            .h(crate::window_chrome::header_height(window))
            .pl(inset)
            // Fixed-pixel exception: macOS 26+ rounds the window corners more, so the
            // right-hand controls need the same 12px breathing room as the left inset.
            .pr(px(16.))
            .flex()
            .items_center()
            .gap(px(6.));
        window_drag_area(id, bar, window, cx)
    }
}
