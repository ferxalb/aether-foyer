use super::*;

impl Workspace {
    pub(in crate::workspace::root) fn session_tab(
        &self,
        session: &TermSession,
        active: bool,
        shown: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let exited = session.view.read(cx).exited();
        let id = session.id;
        let project = session.project;
        let dot = self.session_status_dot(session, exited, &theme);
        div()
            .id(("session-tab", id))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .pl(px(10.))
            .pr(px(4.))
            .rounded(px(7.))
            .flex_none()
            .max_w(px(200.))
            .cursor_pointer()
            .text_size(theme.text(13.))
            .when(active, |element| {
                element
                    .bg(theme.colors.accent)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |element| {
                element
                    .when(!shown, |element| {
                        element.text_color(theme.colors.muted_foreground)
                    })
                    .hover(|style| style.bg(theme.colors.accent.opacity(0.5)))
            })
            .when(exited.is_some(), |element| element.opacity(0.7))
            .aria_label(format!("{} session", session.kind.label()))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| this.load_tab_menu(id, cx)),
            )
            .on_click(
                cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                    this.select_session(project, id, cx);
                    if event.click_count() == 2 {
                        this.open_modal(Modal::RenameSession(id), window, cx);
                    }
                }),
            )
            .child(self.session_icon(session, active, shown, &theme))
            .when_some(dot, |element, (color, label)| {
                element.child(tab_status_dot(id, color, label))
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(self.session_label(session, cx)),
            )
            .child(self.close_tab_button(id, &theme, cx))
            .into_any_element()
    }

    fn session_status_dot(
        &self,
        session: &TermSession,
        exited: Option<crate::terminal::Exit>,
        theme: &UiTheme,
    ) -> Option<(Hsla, &'static str)> {
        if let Some(report) = self.reported(session).filter(|_| exited.is_none()) {
            let color = match report.activity {
                Activity::NeedsInput => theme.colors.warning,
                Activity::Starting | Activity::Working | Activity::Tool => theme.colors.info,
                Activity::Idle => theme.colors.success,
                Activity::Unknown | Activity::Ended => theme.colors.muted_foreground,
            };
            return Some((color.into(), report.activity.label()));
        }
        exited
            .filter(|exit| exit.code != 0 && !session.exit_seen)
            .map(|_| (theme.colors.destructive.into(), "Exited with an error"))
    }

    fn session_icon(
        &self,
        session: &TermSession,
        active: bool,
        shown: bool,
        theme: &UiTheme,
    ) -> gpui_kit::Svg {
        let icon = kind_icon(session.kind);
        let foreground = if active || shown {
            theme.colors.foreground
        } else {
            theme.colors.muted_foreground
        };
        hugeicon(icon)
            .size(px(14.))
            .flex_none()
            .text_color(crate::icons::icon_color(icon, theme.mode, foreground))
    }

    fn close_tab_button(
        &self,
        id: usize,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        div()
            .id(("close-tab", id))
            .flex()
            .items_center()
            .justify_center()
            .size(px(20.))
            .flex_none()
            .rounded(px(5.))
            .hover(|style| style.bg(theme.colors.muted))
            .aria_label("Close session")
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.request_close_session(id, window, cx);
            }))
            .child(
                hugeicon(HugeIcon::X)
                    .size(px(13.))
                    .text_color(theme.colors.muted_foreground),
            )
    }
}

fn tab_status_dot(
    id: usize,
    color: Hsla,
    label: &'static str,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(("tab-dot", id))
        .size(px(7.))
        .flex_none()
        .rounded_full()
        .bg(color)
        .aria_label(label)
}
