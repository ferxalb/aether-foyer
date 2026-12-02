//! The composer: an explicit Shell / Agent mode, a compact multi-line input (Enter sends,
//! Shift+Enter starts a new line), the model in Agent mode, Send or Stop, and a line that
//! states the authority: where a command runs, or who the agent's turn goes to and that
//! edits and commands ask first.

use gpui_kit::{
    Context, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, div, px,
};

use super::view::display_path;
use super::{ProjectContext, WorkSurface, keys};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    input::Textarea,
    kbd::Kbd,
    select::Select,
    tabs::{Tab, Tabs, TabsSize},
    theme::UiTheme,
};
use crate::work::composer::Mode;

impl WorkSurface {
    pub(super) fn render_composer(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let agent = self.mode == Mode::Instruct
            && self.provider.configured()
            && !self.provider.is_fixture();
        let model = agent.then(|| {
            div()
                .w(px(180.))
                .flex_none()
                .child(Select::new(&self.model_select).aria_label("Model"))
        });
        let row = div()
            .flex()
            .items_end()
            .gap(theme.space(2.))
            .child(self.mode_switch(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Textarea::new(&self.composer).aria_label("Composer")),
            )
            .children(model)
            .child(
                div()
                    .debug_selector(|| "work-submit".into())
                    .child(self.submit_button(context, cx)),
            );
        div()
            .flex_none()
            .border_t_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .w_full()
                    .max_w(px(super::view::LOG_MAX_WIDTH))
                    .mx_auto()
                    .px(theme.space(6.))
                    .pt(theme.space(3.))
                    .pb(theme.space(3.))
                    .flex()
                    .flex_col()
                    .gap(theme.space(2.))
                    .child(row)
                    .child(self.composer_note(context, theme)),
            )
    }

    /// Send (or Run / Record), or Stop while the session's agent turn runs.
    fn submit_button(&self, context: &ProjectContext, cx: &mut Context<Self>) -> Button {
        let running = self
            .current(context.id)
            .map(|s| s.id)
            .filter(|id| self.turn_active(*id));
        if let Some(session) = running {
            return Button::new("work-stop")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .aria_label("Stop the agent")
                .label("Stop")
                .on_click(cx.listener(move |this, _, _, cx| this.stop_turn(session, cx)));
        }
        let (label, aria) = match self.mode {
            Mode::Shell => ("Run", "Run command"),
            Mode::Instruct if self.provider.configured() => ("Send", "Send to the agent"),
            Mode::Instruct => ("Record", "Record instruction"),
        };
        Button::new("work-submit")
            .variant(ButtonVariant::Default)
            .size(ButtonSize::Sm)
            .aria_label(aria)
            .label(label)
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
    }

    fn mode_switch(&self, cx: &mut Context<Self>) -> Tabs {
        let weak = cx.entity().downgrade();
        Tabs::new("work-mode")
            .size(TabsSize::Sm)
            .aria_label("Composer mode")
            .selected(self.mode.label())
            .item(Tab::new(
                "work-mode-shell",
                Mode::Shell.label(),
                Mode::Shell.label(),
            ))
            .item(Tab::new(
                "work-mode-instruct",
                Mode::Instruct.label(),
                Mode::Instruct.label(),
            ))
            .on_change(move |value, window, cx| {
                let value = value.clone();
                weak.update(cx, |this, cx| {
                    if value.as_ref() != this.mode.label() {
                        this.toggle_mode(window, cx);
                    }
                })
                .ok();
            })
    }

    /// States the execution authority (shell), the agent's provider and rules, or that no
    /// provider is set up.
    fn composer_note(&self, context: &ProjectContext, theme: &UiTheme) -> gpui_kit::Div {
        let place = display_path(&context.cwd());
        let text: SharedString = match self.mode {
            Mode::Shell => format!("Local · {place} · no terminal input").into(),
            Mode::Instruct if self.provider.configured() && context.folder.is_none() => {
                "The agent needs a project folder. Instructions are recorded, not sent.".into()
            }
            Mode::Instruct if self.provider.configured() => {
                format!("{} · reads run, edits and commands ask first · Local · {place}", self.provider.label()).into()
            }
            Mode::Instruct => match &self.provider.key_state {
                super::provider::KeyState::Error(e) => format!("The API key could not be read: {e}").into(),
                super::provider::KeyState::Loading => "Reading the API key…".into(),
                _ => "No model provider is set up (Settings › Agents). Instructions are recorded, not sent.".into(),
            },
        };
        div()
            .flex()
            .items_center()
            .gap(theme.space(2.))
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(Kbd::new(keys::MODE))
            .child("mode")
            .child(Kbd::new(keys::CANCEL))
            .child("stop")
    }
}
