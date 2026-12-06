//! Provider selection and first-party credentials in the Agent composer.

use gpui_kit::{Anchor, Context, InteractiveElement as _, ParentElement as _, Styled as _, div};

use super::{WorkSurface, provider_kind::ProviderKind};
use crate::icons::{HugeIcon, hugeicon};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant, style_button},
    popover::{popover, popover_popup, popover_title},
    theme::UiTheme,
};

impl WorkSurface {
    pub(super) fn provider_picker(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let label = self.provider.endpoint_label();
        let weak = cx.entity().downgrade();
        let theme = UiTheme::read(cx);
        let trigger = style_button(
            gpui_kit::base::Button::new("agent-provider-trigger"),
            false,
            ButtonVariant::Ghost,
            ButtonSize::Sm,
            theme,
        )
        .accessibility_label(format!("Agent provider, {label}"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.space(1.))
                .max_w(theme.space(36.))
                .child(div().min_w_0().truncate().child(label))
                .child(
                    hugeicon(HugeIcon::ChevronDown)
                        .size(theme.space(3.))
                        .flex_none(),
                ),
        );
        div()
            .flex_none()
            .debug_selector(|| "agent-provider-picker".into())
            .child(
                popover("agent-provider-picker")
                    .anchor(Anchor::BottomLeft)
                    .offset(theme.space(1.))
                    .trigger(trigger)
                    .content(move |_, _, cx| {
                        weak.update(cx, |this, cx| this.provider_picker_content(cx))
                            .unwrap_or_else(|_| div())
                    }),
            )
    }

    fn provider_picker_content(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let theme = UiTheme::read(cx);
        let width = theme.space(104.);
        let gap = theme.space(1.);
        let compatible = self.provider.uses_compatible_endpoint();
        let options = [
            (ProviderKind::OpenAi, None, "OpenAI"),
            (ProviderKind::Anthropic, None, "Anthropic"),
        ]
        .into_iter()
        .chain(
            self.provider
                .compatible_endpoints()
                .into_iter()
                .map(|url| (ProviderKind::OpenAi, Some(url), url)),
        );
        let options: Vec<_> = options
            .map(|(kind, endpoint, label)| {
                let active = kind == self.provider.kind
                    && endpoint.map_or(!compatible, |url| url == self.provider.base_url);
                let endpoint = endpoint.map(str::to_owned);
                let id = format!("agent-provider-{label}");
                div()
                    .debug_selector({
                        let id = id.clone();
                        move || id.into()
                    })
                    .child(
                        Button::new(id)
                            .w_full()
                            .size(ButtonSize::Sm)
                            .variant(if active {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Ghost
                            })
                            .label(label.to_owned())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_provider(kind, endpoint.as_deref(), None, window, cx);
                            })),
                    )
            })
            .collect();
        let key = (!compatible).then(|| self.provider_key_controls(cx));
        div().child(
            popover_popup("agent-provider-content", "Agent providers", cx)
                .w(width)
                .child(popover_title(cx).child("Provider"))
                .child(div().flex().flex_col().gap(gap).children(options))
                .children(key),
        )
    }
}
