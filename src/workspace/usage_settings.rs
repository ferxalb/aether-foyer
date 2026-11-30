//! The two independent usage opt-ins, shown under Settings › Agents.

use super::*;

type Row<'a> = &'a dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div;

impl Workspace {
    pub(in crate::workspace::root) fn render_usage_settings(
        &mut self,
        row: Row,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .child(row(
                "Claude Code usage".into(),
                "Optional, separate from tracking. Claude Code sessions started from Foyer report model, effort, \
                 context use, subscription limits and its cost estimate through a status line that Foyer adds with \
                 --settings. Your own settings are never changed, and an existing status line (yours, a project's or \
                 your organization's) is always kept. Applies to new sessions."
                    .into(),
                Switch::new("usage-claude")
                    .aria_label("Collect Claude Code usage")
                    .checked(self.usage.claude)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.usage.claude = *value;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
            .child(row(
                "Forward my status line".into(),
                "Optional. If you already have a Claude Code status line (user or project settings), Foyer can \
                 run it for new sessions through a small bridge that records the usage data and passes Claude \
                 Code's input to your command unchanged. Your command, its output and your settings files are \
                 not modified, and organization-managed status lines are never touched. Needs “Claude Code usage”."
                    .into(),
                Switch::new("usage-bridge")
                    .aria_label("Forward my status line through Foyer")
                    .checked(self.usage.bridge)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.usage.bridge = *value;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
            .child(row(
                "Codex usage".into(),
                "Optional. Asks the installed Codex, through its app-server, for your account and rate limits, only \
                 when you refresh or open Usage and the data is stale. Uses Codex’s existing sign-in; Foyer reads no \
                 credentials and never starts a model request."
                    .into(),
                Switch::new("usage-codex")
                    .aria_label("Read Codex usage")
                    .checked(self.usage.codex)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.usage.codex = *value;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
    }
}
