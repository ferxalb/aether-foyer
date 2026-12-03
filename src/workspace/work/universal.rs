//! Universal Render uses the timeline's own rows and native controls, with no inner surface.
use super::WorkSurface;
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};
use crate::work::{
    Event,
    event::StepId,
    session::SessionId,
    turn_event::TurnEvent,
    universal::{Kind, Surface},
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, div, px, relative,
};

impl WorkSurface {
    pub(super) fn render_component(
        &self,
        session: SessionId,
        step: StepId,
        call: u32,
        index: usize,
        surface: &Surface,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = self.render_native(session, step, call, index, surface, theme, cx);
        div()
            .ml(px(24.))
            .text_size(theme.text(13.))
            .line_height(theme.text(20.))
            .text_color(theme.colors.foreground)
            .child(content)
            .into_any_element()
    }

    fn render_native(
        &self,
        session: SessionId,
        step: StepId,
        call: u32,
        index: usize,
        surface: &Surface,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &surface.components[index];
        match &c.kind {
            Kind::Stack {
                children,
                horizontal,
            } => {
                let mut stack = div().flex().gap(theme.space(4.)).w_full();
                if !horizontal {
                    stack = stack.flex_col();
                }
                for &child in children {
                    stack =
                        stack.child(div().flex_1().min_w_0().child(
                            self.render_native(session, step, call, child, surface, theme, cx),
                        ));
                }
                return stack.into_any_element();
            }
            Kind::Text { emphasis } => {
                return div()
                    .text_size(theme.text(if *emphasis { 28. } else { 13. }))
                    .text_color(if *emphasis {
                        theme.colors.foreground
                    } else {
                        theme.colors.muted_foreground
                    })
                    .child(c.label.clone())
                    .into_any_element();
            }
            Kind::Chart { values, max } => {
                let mut chart = div()
                    .flex()
                    .items_end()
                    .gap(theme.space(2.))
                    .h(px(96.))
                    .w_full();
                for v in values {
                    let value = surface.binding_value(v);
                    chart = chart.child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .justify_end()
                            .h_full()
                            .child(
                                div()
                                    .text_size(theme.text(11.))
                                    .child(format!("{value:.2}")),
                            )
                            .child(
                                div()
                                    .h(px(64. * (value / max).clamp(0., 1.) as f32))
                                    .bg(theme.colors.foreground),
                            ),
                    );
                }
                return div()
                    .flex()
                    .flex_col()
                    .gap(theme.space(2.))
                    .child(
                        div()
                            .text_color(theme.colors.muted_foreground)
                            .child(c.label.clone()),
                    )
                    .child(chart)
                    .into_any_element();
            }
            _ => {}
        }
        let value = surface.value(c);
        let shown = format!(
            "{value:.2}{}{}",
            if c.unit.is_empty() { "" } else { " " },
            c.unit
        );
        let line = div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .w_full()
            .child(div().flex_1().min_w_0().child(c.label.clone()));
        let content = match &c.kind {
            Kind::Number {
                min,
                max,
                step: increment,
                ..
            } => {
                let button = |up: bool| {
                    let next =
                        (value + if up { *increment } else { -*increment }).clamp(*min, *max);
                    let id = c.id.clone();
                    let selector = format!("render-{step}-{call}-{id}-{up}");
                    div().debug_selector(move || selector.clone()).child(
                        Button::new(format!("render-{step}-{call}-{id}-{up}"))
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::IconXs)
                            .label(if up { "+" } else { "−" })
                            .aria_label(format!(
                                "{} {}",
                                if up { "Increase" } else { "Decrease" },
                                c.label
                            ))
                            .disabled(next == value)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.change_render_value(session, step, call, id.clone(), next, cx)
                            })),
                    )
                };
                line.child(button(false))
                    .child(
                        div()
                            .min_w(px(86.))
                            .text_align(gpui_kit::TextAlign::Center)
                            .child(shown),
                    )
                    .child(button(true))
                    .into_any_element()
            }
            Kind::Metric { .. } if c.prominent => div()
                .flex()
                .flex_col()
                .gap(theme.space(1.))
                .child(
                    div()
                        .text_color(theme.colors.muted_foreground)
                        .child(c.label.clone()),
                )
                .child(
                    div()
                        .text_size(theme.text(40.))
                        .line_height(theme.text(48.))
                        .child(shown),
                )
                .into_any_element(),
            Kind::Metric { .. } => line
                .child(div().text_size(theme.text(17.)).child(shown))
                .into_any_element(),
            Kind::Bar { max, .. } => div()
                .flex()
                .flex_col()
                .gap(theme.space(2.))
                .child(line.child(shown))
                .child(
                    div().h(px(5.)).w_full().bg(theme.colors.muted).child(
                        div()
                            .h_full()
                            .w(relative((value / max).clamp(0., 1.) as f32))
                            .bg(theme.colors.foreground),
                    ),
                )
                .into_any_element(),
            _ => unreachable!("container handled above"),
        };
        content
    }

    fn change_render_value(
        &mut self,
        session: SessionId,
        step: StepId,
        call: u32,
        component: String,
        value: f64,
        cx: &mut Context<Self>,
    ) {
        let event = Event::Turn(TurnEvent::ValueChanged {
            step,
            call,
            component,
            value,
        });
        if self
            .session_mut(session)
            .is_some_and(|s| s.apply(crate::work::now_ms(), event).is_ok())
        {
            self.persist(session, true);
            cx.notify();
        }
    }
}
