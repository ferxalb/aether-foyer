//! Settings › General: whether work sessions are saved, and deleting all saved history.

use super::*;

type Row<'a> = &'a dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div;

impl Workspace {
    pub(in crate::workspace::root) fn work_history_settings(
        &mut self,
        row: Row,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let work = self.work.read(cx);
        let saved = work.saved_session_count();
        let armed = work.delete_all_armed();
        let delete = Button::new("work-delete-all")
            .variant(if armed {
                ButtonVariant::Destructive
            } else {
                ButtonVariant::Outline
            })
            .size(ButtonSize::Sm)
            .label(if armed {
                "Delete permanently"
            } else {
                "Delete all…"
            })
            .disabled(saved == 0 && !armed)
            .on_click(cx.listener(|this, _, _, cx| {
                this.work.update(cx, |work, cx| work.delete_all_clicked(cx));
                cx.notify();
            }));
        let controls = div()
            .flex()
            .items_center()
            .gap(self.theme(cx).space(2.5))
            .child(
                div()
                    .debug_selector(|| "work-delete-all".into())
                    .child(delete),
            )
            .child(
                Switch::new("save-work-history")
                    .aria_label("Save work sessions")
                    .checked(self.save_work_history)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.set_save_work_history(*value, cx)
                    })),
            )
            .into_any_element();
        let count = match saved {
            0 => "No sessions are saved.".to_string(),
            1 => "1 session is saved.".to_string(),
            n => format!("{n} sessions are saved."),
        };
        row(
            "Save work sessions".into(),
            format!(
                "Commands, their output, instructions and times are kept on this computer, readable only by \
                 your user account, until you delete them, so sessions survive restarts. Nothing is sent \
                 anywhere. Recognizable secrets (tokens, passwords, private keys) are masked before saving, \
                 but masking is best effort. Turned off, new sessions are \
                 temporary; existing history stays until deleted. {count}"
            )
            .into(),
            controls,
        )
    }

    /// Settings › General: whether approved commands run confined.
    pub(in crate::workspace::root) fn work_sandbox_setting(
        &mut self,
        row: Row,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let on = crate::work::sandbox::enabled();
        row(
            "Sandbox commands".into(),
            "Approved commands may write only inside the project folder and temporary folders, and \
             cannot read SSH, cloud or registry credentials, agent logins or Foyer's saved history. \
             Where no sandbox exists the command is refused. Applies to \
             commands started after the change."
                .into(),
            Switch::new("work-sandbox")
                .aria_label("Sandbox commands")
                .checked(on)
                .on_change(cx.listener(|_, value: &bool, _, cx| {
                    crate::work::sandbox::set_enabled(*value);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    /// Settings › General: whether confined commands may use the network.
    pub(in crate::workspace::root) fn work_network_setting(
        &mut self,
        row: Row,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        row(
            "Network for sandboxed commands".into(),
            "Turn off to stop sandboxed commands from opening network connections, so nothing they \
             can read leaves this computer. Package installs and fetches then fail. Needs the \
             sandbox on; applies to commands started after the change."
                .into(),
            Switch::new("work-network")
                .aria_label("Network for sandboxed commands")
                .checked(crate::work::sandbox::network())
                .disabled(!crate::work::sandbox::enabled())
                .on_change(cx.listener(|_, value: &bool, _, cx| {
                    crate::work::sandbox::set_network(*value);
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn theme(&self, cx: &App) -> UiTheme {
        UiTheme::read(cx).clone()
    }
}
