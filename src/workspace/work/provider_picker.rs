//! Provider selection and first-party credentials in the Agent composer.

use gpui_kit::{
    Anchor, Context, InteractiveElement as _, ParentElement as _, Styled as _, div, px,
};

use super::{
    WorkSurface,
    provider::{CREDENTIAL_URL, KeyState},
    provider_kind::ProviderKind,
};
use crate::harness::openai::config::OPENAI_BASE_URL;
use crate::icons::{HugeIcon, hugeicon};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant, style_button},
    popover::{popover, popover_popup, popover_title},
    theme::UiTheme,
};

impl WorkSurface {
    pub(super) fn provider_picker(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let label = self.provider.endpoint_label();
        let (status, tone) = self.provider_key_status();
        let logo = provider_icon(self.provider.kind, self.provider.uses_compatible_endpoint());
        let weak = cx.entity().downgrade();
        let theme = UiTheme::read(cx);
        let trigger = style_button(
            gpui_kit::base::Button::new("agent-provider-trigger"),
            false,
            ButtonVariant::Ghost,
            ButtonSize::Sm,
            theme,
        )
        .accessibility_label(format!("Agent provider, {label}, {status}"))
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.space(1.5))
                .child(hugeicon(logo).size(px(14.)).flex_none())
                .child(
                    div()
                        .max_w(theme.space(32.))
                        .min_w_0()
                        .truncate()
                        .child(label),
                )
                .child(key_label(status, tone, theme))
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
        let gap = theme.space(0.5);
        let padding = theme.space(3.);
        let border = theme.colors.border;
        let credential_gap = theme.space(2.);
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
                let url = match kind {
                    ProviderKind::Anthropic => CREDENTIAL_URL,
                    ProviderKind::OpenAi => endpoint.unwrap_or(OPENAI_BASE_URL),
                };
                let (status, tone) = if active {
                    self.provider_key_status()
                } else if self.provider.key_saved_for(url) {
                    ("Key saved", KeyTone::Saved)
                } else {
                    ("No key saved", KeyTone::Neutral)
                };
                let logo = provider_icon(kind, endpoint.is_some());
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
                            .size(ButtonSize::Default)
                            .variant(if active {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Ghost
                            })
                            .aria_label(format!(
                                "{label}, {status}{}",
                                if active { ", selected" } else { "" }
                            ))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(theme.space(2.))
                                    .child(hugeicon(logo).size(px(16.)).flex_none())
                                    .child(
                                        div().flex_1().min_w_0().truncate().child(label.to_owned()),
                                    )
                                    .child(key_label(status, tone, theme))
                                    .child(div().w(px(14.)).flex_none().children(active.then(
                                        || {
                                            hugeicon(HugeIcon::Check)
                                                .size(px(14.))
                                                .text_color(theme.colors.foreground)
                                        },
                                    ))),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_provider(kind, endpoint.as_deref(), None, window, cx);
                            })),
                    )
            })
            .collect();
        let credentials = (!compatible).then(|| {
            div()
                .border_t_1()
                .border_color(border)
                .pt(padding)
                .flex()
                .flex_col()
                .gap(credential_gap)
                .child(popover_title(cx).child("API key"))
                .child(self.provider_key_controls(cx))
        });
        div().child(
            popover_popup("agent-provider-content", "Agent providers", cx)
                .w(width)
                .p(padding)
                .child(popover_title(cx).child("Agent provider"))
                .child(div().flex().flex_col().gap(gap).children(options))
                .children(credentials),
        )
    }

    fn provider_key_status(&self) -> (&'static str, KeyTone) {
        match &self.provider.key_state {
            KeyState::Ready => ("Key saved", KeyTone::Saved),
            KeyState::Missing => ("No key saved", KeyTone::Neutral),
            KeyState::Loading => ("Key pending…", KeyTone::Neutral),
            KeyState::Error(_) if self.provider.key_saved() => {
                ("Key saved · Error", KeyTone::Error)
            }
            KeyState::Error(_) => ("Key error", KeyTone::Error),
        }
    }
}

#[derive(Clone, Copy)]
enum KeyTone {
    Saved,
    Neutral,
    Error,
}

fn key_label(text: &'static str, tone: KeyTone, theme: &UiTheme) -> gpui_kit::Div {
    let color = match tone {
        KeyTone::Saved => theme.colors.success,
        KeyTone::Neutral => theme.colors.muted_foreground,
        KeyTone::Error => theme.colors.warning,
    };
    div()
        .flex_none()
        .whitespace_nowrap()
        .text_size(theme.text(11.))
        .text_color(color)
        .child(text)
}

fn provider_icon(kind: ProviderKind, compatible: bool) -> HugeIcon {
    match kind {
        ProviderKind::Anthropic => HugeIcon::Anthropic,
        ProviderKind::OpenAi if compatible => HugeIcon::SquareTerminal,
        ProviderKind::OpenAi => HugeIcon::OpenAi,
    }
}
